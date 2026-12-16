//! Application state, screen time, AI usage, notifications, clipboard, focus, weather, and springs.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::pet::{Mood, PetState};
use crate::providers::audio::AudioLevelSnapshot;
use crate::providers::lyrics::{
    active_lines_at, classify_song_sentiment, LyricsData, LyricsState, SongSentiment,
};
use crate::providers::metrics::{MetricKind, MetricsSnapshot};
use crate::providers::notifications::{NotificationSnapshot, ToastItem};
use crate::providers::screentime::{classify_ai_app, pretty_exe_label};
use crate::providers::weather::WeatherState;
use crate::providers::{MediaCommand, MediaSnapshot};
use crate::render::Spring;
use crate::settings::{
    AppShortcut, CalEvent, CollapsedStyle, KokoStore, RingLogger, ScreenTimeEntry, TodoItem,
};
use crate::ui::{
    collapsed_metrics_width, AiSubView, HitZone, IslandLayout, IslandMode, IslandTab,
    CAL_QUICK_NOTES, COLLAPSED_EYES_H_DIP, COLLAPSED_EYES_RADIUS_DIP, COLLAPSED_EYES_W_DIP,
    COLLAPSED_FOCUS_H_DIP, COLLAPSED_FOCUS_RADIUS_DIP, COLLAPSED_FOCUS_W_DIP, COLLAPSED_H_DIP,
    COLLAPSED_MEDIA_H_DIP, COLLAPSED_MEDIA_RADIUS_DIP, COLLAPSED_MEDIA_W_DIP,
    COLLAPSED_NOTIF_W_DIP, COLLAPSED_RADIUS_DIP, COLLAPSED_W_DIP, COLLAPSED_WEATHER_W_DIP,
    EXPANDED_H_DIP, EXPANDED_RADIUS_DIP, EXPANDED_W_DIP, THIN_BAR_H_DIP, THIN_BAR_RADIUS_DIP,
    THIN_BAR_W_DIP, TODO_PRESETS,
};

const BORED_IDLE_MS: u32 = 18_000;
const SLEEP_IDLE_MS: u32 = 60_000;
const FOCUS_PRESETS_MIN: [u32; 3] = [15, 25, 45];
const AI_BUDGET_PRESETS_MIN: [u32; 3] = [60, 120, 240];

/// Active inline text input target inside the expanded island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTarget {
    Todo,
    CalendarNote,
    WeatherCity,
}

/// Side-effect requested by UI interactions for the platform layer to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    None,
    Media(MediaCommand),
    EnableKeyboardInput(bool),
    LaunchApp(String),
    FocusCompleted,
    ConfigureWeather { enabled: bool, city: String },
    RefreshWeather,
    DismissNotification(u32),
    ClearNotifications,
    CopyClipboard(String),
    ReorientPosition,
}

/// Snapshot of local date/time from Windows `GetLocalTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Default for LocalDateTime {
    fn default() -> Self {
        Self {
            year: 2026,
            month: 1,
            day: 1,
            hour: 12,
            minute: 0,
        }
    }
}

impl LocalDateTime {
    pub fn date_key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Lightweight RAM and battery snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemVitals {
    pub ram_pct: u8,
    pub battery_pct: Option<u8>,
    pub ac_online: bool,
}

/// Single clipboard text entry stored in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEntry {
    pub text: String,
    pub time_label: String,
}

/// Display row for an AI model app in the `AI` tab.
#[derive(Debug, Clone)]
pub struct AiUsageRow {
    pub name: String,
    pub is_live: bool,
    pub secs: u32,
    pub used_pct: u8,
    pub is_quota: bool,
}

/// Pomodoro / Focus countdown timer.
#[derive(Debug, Clone)]
pub struct FocusTimer {
    pub duration_secs: u32,
    base_remaining_secs: u32,
    pub running: bool,
    started_at: Option<Instant>,
}

impl FocusTimer {
    pub fn new(minutes: u32) -> Self {
        let secs = minutes.clamp(5, 120) * 60;
        Self {
            duration_secs: secs,
            base_remaining_secs: secs,
            running: false,
            started_at: None,
        }
    }

    pub fn remaining_secs(&self) -> u32 {
        if let (true, Some(start)) = (self.running, self.started_at) {
            let elapsed = start.elapsed().as_secs() as u32;
            self.base_remaining_secs.saturating_sub(elapsed)
        } else {
            self.base_remaining_secs
        }
    }

    pub fn progress(&self) -> f32 {
        if self.duration_secs == 0 {
            return 0.0;
        }
        1.0 - (self.remaining_secs() as f32 / self.duration_secs as f32)
    }

    pub fn toggle(&mut self) {
        if self.running {
            self.base_remaining_secs = self.remaining_secs();
            self.running = false;
            self.started_at = None;
        } else {
            if self.base_remaining_secs == 0 {
                self.base_remaining_secs = self.duration_secs;
            }
            self.running = true;
            self.started_at = Some(Instant::now());
        }
    }

    pub fn start_minutes(&mut self, minutes: u32) {
        let secs = minutes.clamp(5, 120) * 60;
        self.duration_secs = secs;
        self.base_remaining_secs = secs;
        self.running = true;
        self.started_at = Some(Instant::now());
    }

    pub fn set_minutes(&mut self, minutes: u32) {
        let secs = minutes.clamp(5, 120) * 60;
        self.duration_secs = secs;
        self.base_remaining_secs = secs;
        self.running = false;
        self.started_at = None;
    }

    pub fn adjust_minutes(&mut self, delta_min: i32) {
        let current_min = (self.duration_secs / 60) as i32;
        let next_min = (current_min + delta_min).clamp(5, 120) as u32;
        self.set_minutes(next_min);
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.started_at = None;
        self.base_remaining_secs = self.duration_secs;
    }

    pub fn check_completed(&mut self) -> bool {
        if self.running && self.remaining_secs() == 0 {
            self.running = false;
            self.started_at = None;
            self.base_remaining_secs = self.duration_secs;
            return true;
        }
        false
    }
}

/// 60-second calm guided breathing break (4s inhale / 4s hold / 4s exhale).
#[derive(Debug, Clone, Default)]
pub struct BreatheSession {
    pub active: bool,
    pub elapsed_s: f32,
}

impl BreatheSession {
    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.elapsed_s = 0.0;
    }

    pub fn step(&mut self, dt: f32) {
        if !self.active {
            return;
        }
        self.elapsed_s += dt;
        if self.elapsed_s >= 60.0 {
            self.active = false;
            self.elapsed_s = 0.0;
        }
    }

    pub fn phase_label_and_scale(&self) -> (&'static str, f32) {
        let cycle = self.elapsed_s % 12.0;
        if cycle < 4.0 {
            ("Inhale...", 0.45 + 0.55 * (cycle / 4.0))
        } else if cycle < 8.0 {
            ("Hold...", 1.0)
        } else {
            ("Exhale...", 1.0 - 0.55 * ((cycle - 8.0) / 4.0))
        }
    }
}

/// Combined display entry for the Apps tab.
#[derive(Debug, Clone)]
pub struct AppTileEntry {
    pub name: String,
    pub path: String,
    pub is_fav: bool,
}

/// UI thread-owned application state.
pub struct AppState {
    pub mode: IslandMode,
    pub active_tab: IslandTab,
    pub ai_sub_view: AiSubView,
    pub is_visible: bool,
    pub is_hovered: bool,
    pub thin_peek_active: bool,
    thin_leave_at: Option<Instant>,
    pub audio: AudioLevelSnapshot,
    pub ambient_energy: f32,
    pub ambient_hue: f32,
    pub pet: PetState,
    pub media: MediaSnapshot,
    pub lyrics: LyricsState,
    pub metrics: MetricsSnapshot,
    pub weather: WeatherState,
    pub notifications: NotificationSnapshot,
    pub active_notif_toast: Option<(ToastItem, Instant)>,
    pub clipboard_capture_enabled: bool,
    pub clipboard_items: Vec<ClipEntry>,
    pub clip_page: usize,
    pub clip_copied_flash_until: Option<Instant>,
    pub running_ai_apps: HashSet<String>,
    pub codex_quota_pct: Option<u8>,
    pub media_phase: f32,
    pub focus: FocusTimer,
    pub breathe: BreatheSession,
    pub vitals: SystemVitals,
    pub now_local: LocalDateTime,
    pub cal_view_year: i32,
    pub cal_view_month: u8,
    pub cal_selected_day: u8,
    pub store: KokoStore,
    pub recent_apps: Vec<AppShortcut>,
    pub todo_page: usize,
    pub active_input: Option<InputTarget>,
    pub todo_draft: String,
    pub cal_note_draft: String,
    pub weather_city_draft: String,
    pub width: Spring,
    pub height: Spring,
    pub radius: Spring,
    pub hover_glow: Spring,
    pub logger: RingLogger,
    user_idle_ms: u32,
    malfunction_until: Option<Instant>,
    last_screen_tick: Instant,
    last_save_tick: Instant,
    last_tick: Instant,
}

impl AppState {
    /// Initializes application state and loads persisted store.
    pub fn new(log_enabled: bool, local_now: LocalDateTime) -> Self {
        let mut store = KokoStore::load();
        let today = local_now.date_key();
        if store.screen_date != today {
            store.screen_date = today;
            store.screen_time.clear();
        }
        let focus = FocusTimer::new(store.focus_minutes);
        let weather_city_draft = store.weather_city.clone();
        let weather_enabled = store.weather_enabled;
        let now = Instant::now();
        let mut state = Self {
            mode: IslandMode::Collapsed,
            active_tab: IslandTab::Home,
            ai_sub_view: AiSubView::AiUsage,
            is_visible: true,
            is_hovered: false,
            thin_peek_active: false,
            thin_leave_at: None,
            audio: AudioLevelSnapshot::default(),
            ambient_energy: 0.0,
            ambient_hue: 195.0,
            pet: PetState::new(),
            media: MediaSnapshot::default(),
            lyrics: LyricsState::Idle,
            metrics: MetricsSnapshot::default(),
            weather: if weather_enabled {
                WeatherState::Loading
            } else {
                WeatherState::Disabled
            },
            notifications: NotificationSnapshot::default(),
            active_notif_toast: None,
            clipboard_capture_enabled: true,
            clipboard_items: Vec::new(),
            clip_page: 0,
            clip_copied_flash_until: None,
            running_ai_apps: HashSet::new(),
            codex_quota_pct: None,
            media_phase: 0.0,
            focus,
            breathe: BreatheSession::default(),
            vitals: SystemVitals::default(),
            now_local: local_now,
            cal_view_year: local_now.year,
            cal_view_month: local_now.month,
            cal_selected_day: local_now.day,
            store,
            recent_apps: Vec::new(),
            todo_page: 0,
            active_input: None,
            todo_draft: String::new(),
            cal_note_draft: String::new(),
            weather_city_draft,
            width: Spring::new(COLLAPSED_W_DIP, 280.0, 26.0),
            height: Spring::new(COLLAPSED_H_DIP, 280.0, 26.0),
            radius: Spring::new(COLLAPSED_RADIUS_DIP, 280.0, 26.0),
            hover_glow: Spring::new(0.0, 180.0, 22.0),
            logger: RingLogger::new(log_enabled),
            user_idle_ms: 0,
            malfunction_until: None,
            last_screen_tick: now,
            last_save_tick: now,
            last_tick: now,
        };
        state.sync_targets();
        state.width.value = state.width.target;
        state.height.value = state.height.target;
        state.radius.value = state.radius.target;
        state
    }

    /// Returns the ordered list of currently enabled telemetry metrics.
    pub fn enabled_metrics(&self) -> Vec<MetricKind> {
        MetricKind::ALL
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, kind)| self.store.metrics_enabled[i].then_some(kind))
            .collect()
    }

    /// Returns true if a live notification toast banner is active right now.
    pub fn has_active_notif_toast(&self) -> bool {
        self.active_notif_toast
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() < *until)
    }

    /// Returns true if the island is currently collapsed into the ultra-thin top bar.
    pub fn is_thin_resting(&self) -> bool {
        self.mode == IslandMode::Collapsed
            && self.store.collapsed_style == CollapsedStyle::ThinBar
            && !self.thin_peek_active
            && !self.has_active_notif_toast()
    }

    /// Returns true if the collapsed pill currently displays text/stats beside Koko's eyes.
    pub fn has_collapsed_content(&self) -> bool {
        if self.is_thin_resting() {
            return false;
        }
        if self.mode == IslandMode::Collapsed
            && self.store.collapsed_style == CollapsedStyle::EyesOnly
            && !self.has_active_notif_toast()
        {
            return false;
        }
        self.has_active_notif_toast()
            || self.media.has_track()
            || self.focus.running
            || (self.store.stats_in_pill && self.store.metrics_enabled.iter().any(|&b| b))
            || (self.store.weather_in_pill && matches!(self.weather, WeatherState::Ready(_)))
    }

    /// Returns true when background 1Hz system metrics sampling should run.
    pub fn wants_metrics_polling(&self) -> bool {
        let any_enabled = self.store.metrics_enabled.iter().any(|&b| b);
        self.is_visible
            && any_enabled
            && (self.store.stats_in_pill
                || (self.mode == IslandMode::Expanded
                    && matches!(self.active_tab, IslandTab::Stats | IslandTab::Home)))
    }

    /// Returns true when the Core Audio peak meter should sample system audio.
    pub fn wants_audio_metering(&self) -> bool {
        self.is_visible && self.store.ambient_light_enabled
    }

    /// Computes primary and secondary reactive ambient light colors plus intensity `0..1`.
    pub fn ambient_light(&self) -> Option<((f32, f32, f32), (f32, f32, f32), f32)> {
        if !self.store.ambient_light_enabled {
            return None;
        }
        let intensity = (0.12 + self.ambient_energy * 0.88).clamp(0.12, 1.0);
        let c1 = hsl_to_rgb(self.ambient_hue, 0.86, 0.58);
        let stereo_shift = 44.0 + (self.audio.right - self.audio.left).abs() * 70.0;
        let c2 = hsl_to_rgb((self.ambient_hue + stereo_shift) % 360.0, 0.88, 0.60);
        Some((c1, c2, intensity))
    }

    /// Computes the current animated layout in DIPs.
    pub fn layout(&self) -> IslandLayout {
        IslandLayout::compute(
            self.width.value,
            self.height.value,
            self.radius.value,
            self.has_collapsed_content(),
        )
    }

    /// Returns the estimated playback position in milliseconds.
    pub fn current_position_ms(&self) -> i64 {
        self.media.estimated_position_ms(Instant::now())
    }

    /// Returns `(current_lyric_line, next_lyric_line)` for the active playback position.
    pub fn active_lyrics(&self) -> (Option<&str>, Option<&str>) {
        let pos_ms = self.current_position_ms();
        match &self.lyrics {
            LyricsState::Ready(LyricsData::Synced(lines)) => active_lines_at(lines, pos_ms),
            LyricsState::Ready(LyricsData::Plain(text)) => {
                let first = text.lines().map(str::trim).find(|l| !l.is_empty());
                (first, None)
            }
            _ => (None, None),
        }
    }

    /// Total active screen time tracked today in seconds.
    pub fn total_screen_time_secs(&self) -> u32 {
        self.store.screen_time.iter().map(|s| s.secs).sum()
    }

    /// Returns top apps sorted descending by today's screen time.
    pub fn top_screen_time_rows(&self) -> Vec<&ScreenTimeEntry> {
        let mut rows: Vec<&ScreenTimeEntry> = self.store.screen_time.iter().collect();
        rows.sort_by(|a, b| b.secs.cmp(&a.secs));
        rows
    }

    /// Builds AI model app rows (`Antigravity`, `Codex`, `OpenCode`, plus any detected AI apps).
    pub fn ai_usage_rows(&self) -> Vec<AiUsageRow> {
        let budget_secs = (self.store.ai_budget_minutes.max(30) * 60) as u64;
        let mut names: Vec<String> = vec![
            "Antigravity".to_string(),
            "Codex".to_string(),
            "OpenCode".to_string(),
        ];

        for live in &self.running_ai_apps {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(live)) {
                names.push(live.clone());
            }
        }
        for entry in &self.store.screen_time {
            if entry.is_ai && !names.iter().any(|n| n.eq_ignore_ascii_case(&entry.name)) {
                names.push(entry.name.clone());
            }
        }

        let mut rows: Vec<AiUsageRow> = names
            .into_iter()
            .map(|name| {
                let is_live = self.running_ai_apps.iter().any(|n| n.eq_ignore_ascii_case(&name));
                let secs = self
                    .store
                    .screen_time
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&name))
                    .map(|s| s.secs)
                    .unwrap_or(0);

                let (used_pct, is_quota) =
                    if name.eq_ignore_ascii_case("Codex") && self.codex_quota_pct.is_some() {
                        (self.codex_quota_pct.unwrap_or(0), true)
                    } else {
                        let pct = ((secs as u64 * 100) / budget_secs).min(100) as u8;
                        (pct, false)
                    };

                AiUsageRow {
                    name,
                    is_live,
                    secs,
                    used_pct,
                    is_quota,
                }
            })
            .collect();

        rows.sort_by(|a, b| {
            b.is_live
                .cmp(&a.is_live)
                .then_with(|| b.used_pct.cmp(&a.used_pct))
                .then_with(|| b.secs.cmp(&a.secs))
        });
        rows
    }

    /// Builds up to 6 app tiles combining pinned favorites and opt-in recent apps.
    pub fn visible_app_tiles(&self) -> Vec<AppTileEntry> {
        let mut list = Vec::with_capacity(6);
        for app in &self.store.fav_apps {
            if list.len() >= 6 {
                break;
            }
            list.push(AppTileEntry {
                name: app.name.clone(),
                path: app.path.clone(),
                is_fav: true,
            });
        }
        if self.store.recent_capture_enabled {
            for recent in &self.recent_apps {
                if list.len() >= 6 {
                    break;
                }
                if !list.iter().any(|x| x.path.eq_ignore_ascii_case(&recent.path)) {
                    list.push(AppTileEntry {
                        name: recent.name.clone(),
                        path: recent.path.clone(),
                        is_fav: false,
                    });
                }
            }
        }
        list
    }

    /// Returns calendar notes for the currently selected date.
    pub fn selected_day_events(&self) -> Vec<(usize, &CalEvent)> {
        self.store
            .cal_events
            .iter()
            .enumerate()
            .filter(|(_, ev)| {
                ev.year == self.cal_view_year
                    && ev.month == self.cal_view_month
                    && ev.day == self.cal_selected_day
            })
            .collect()
    }

    /// Returns true if the given day in the viewed month has any notes.
    pub fn day_has_event(&self, day: u8) -> bool {
        self.store.cal_events.iter().any(|ev| {
            ev.year == self.cal_view_year && ev.month == self.cal_view_month && ev.day == day
        })
    }

    /// Resets the frame delta clock when resuming from idle sleep so `dt` never spikes.
    pub fn reset_clock(&mut self) {
        self.last_tick = Instant::now();
    }

    /// Advances springs, pet animation, focus/breathe timers, and toast timeouts.
    pub fn step(&mut self) -> UiAction {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.033);
        self.last_tick = now;

        if let Some(until) = self.malfunction_until {
            if now >= until {
                self.malfunction_until = None;
            }
        }
        if let Some((_, until)) = &self.active_notif_toast {
            if now >= *until {
                self.active_notif_toast = None;
                self.sync_targets();
            }
        }
        if let Some(leave_at) = self.thin_leave_at {
            if now >= leave_at {
                self.thin_leave_at = None;
                self.thin_peek_active = false;
                self.sync_targets();
            }
        }
        if let Some(until) = self.clip_copied_flash_until {
            if now >= until {
                self.clip_copied_flash_until = None;
            }
        }

        let mut action = UiAction::None;
        if self.focus.check_completed() {
            self.pet.on_pet();
            self.logger.push("focus timer completed");
            self.sync_targets();
            action = UiAction::FocusCompleted;
        }
        self.breathe.step(dt);

        self.width.step(dt);
        self.height.step(dt);
        self.radius.step(dt);
        self.hover_glow.step(dt);
        self.pet.tick(dt, self.is_hovered);
        self.sync_contextual_mood();

        if self.media.is_playing {
            self.media_phase = (self.media_phase + dt * 5.2) % std::f32::consts::TAU;
        }

        if self.store.ambient_light_enabled {
            let target_e = (self.audio.peak * 1.25 + self.audio.beat * 0.45).clamp(0.0, 1.0);
            let rate = if target_e > self.ambient_energy {
                20.0
            } else {
                5.5
            };
            let alpha = 1.0 - (-rate * dt).exp();
            self.ambient_energy += (target_e - self.ambient_energy) * alpha;
            if self.ambient_energy < 0.005 && target_e == 0.0 {
                self.ambient_energy = 0.0;
            }
            if self.ambient_energy > 0.01 {
                let speed = 22.0 + self.ambient_energy * 170.0 + self.audio.beat * 260.0;
                self.ambient_hue = (self.ambient_hue + dt * speed) % 360.0;
            }
        } else {
            self.ambient_energy = 0.0;
        }
        action
    }

    /// Returns true if any spring, pet animation, timer, or toast needs frames.
    pub fn needs_animation(&self) -> bool {
        self.is_visible
            && (self.media.is_playing
                || self.focus.running
                || self.breathe.active
                || self.has_active_notif_toast()
                || self.thin_leave_at.is_some()
                || (self.store.ambient_light_enabled && self.ambient_energy > 0.01)
                || !self.width.is_settled()
                || !self.height.is_settled()
                || !self.radius.is_settled()
                || !self.hover_glow.is_settled()
                || self.pet.is_animating())
    }

    /// Applies a new SMTC media snapshot and updates spring targets and mood.
    pub fn set_media(&mut self, next: MediaSnapshot) {
        if self.media == next {
            return;
        }
        self.media = next;
        self.sync_targets();
        self.sync_contextual_mood();
        self.reset_clock();
    }

    /// Updates the cached lyrics state and triggers angry mood on network malfunction.
    pub fn set_lyrics(&mut self, next: LyricsState) {
        if self.lyrics == next {
            return;
        }
        if matches!(next, LyricsState::Ready(LyricsData::NetworkError)) {
            self.trigger_malfunction("lyrics network error");
        }
        self.lyrics = next;
        self.sync_contextual_mood();
        self.reset_clock();
    }

    /// Updates real-time telemetry metrics snapshot.
    pub fn set_metrics(&mut self, next: MetricsSnapshot) {
        self.metrics = next;
    }

    /// Updates real-time system audio peak levels for reactive ambient light.
    pub fn set_audio_level(&mut self, next: AudioLevelSnapshot) {
        self.audio = next;
    }

    /// Toggles audio-reactive ambient light on or off.
    pub fn toggle_ambient_light(&mut self) {
        self.store.ambient_light_enabled = !self.store.ambient_light_enabled;
        if !self.store.ambient_light_enabled {
            self.ambient_energy = 0.0;
        }
        self.store.save();
        self.reset_clock();
    }

    /// Updates `wttr.in` weather state and triggers angry mood on weather fetch error.
    pub fn set_weather(&mut self, next: WeatherState) {
        if self.weather == next {
            return;
        }
        if matches!(next, WeatherState::Error) {
            self.trigger_malfunction("weather network error");
        }
        self.weather = next;
        self.sync_targets();
        self.reset_clock();
    }

    /// Applies updated Windows Action Center notifications and pops toast if new.
    pub fn set_notifications(&mut self, next: NotificationSnapshot) {
        if let Some(toast) = next.newest_toast.clone() {
            if self.store.notif_popup_enabled && self.mode == IslandMode::Collapsed {
                self.active_notif_toast = Some((toast, Instant::now() + Duration::from_secs(5)));
                self.pet.on_pet();
                self.sync_targets();
            }
        }
        self.notifications = next;
        self.reset_clock();
    }

    /// Records a newly copied clipboard text item in memory.
    pub fn on_clipboard_text(&mut self, text: String) {
        if !self.clipboard_capture_enabled || text.is_empty() {
            return;
        }
        if self
            .clipboard_items
            .first()
            .is_some_and(|first| first.text == text)
        {
            return;
        }
        self.clipboard_items.retain(|c| c.text != text);
        let time_label = format!("{:02}:{:02}", self.now_local.hour, self.now_local.minute);
        self.clipboard_items.insert(0, ClipEntry { text, time_label });
        if self.clipboard_items.len() > 12 {
            self.clipboard_items.truncate(12);
        }
        self.clip_page = 0;
    }

    /// Triggers an angry malfunction reaction for 6 seconds.
    pub fn trigger_malfunction(&mut self, reason: &str) {
        self.malfunction_until = Some(Instant::now() + Duration::from_secs(6));
        self.logger.push(reason);
        self.sync_contextual_mood();
        self.reset_clock();
    }

    /// Records a foreground executable path in memory when opt-in recent capture is active.
    pub fn record_recent_exe(&mut self, path: String) {
        if !self.store.recent_capture_enabled || path.is_empty() {
            return;
        }
        let file_name = std::path::Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App")
            .to_string();
        if file_name.eq_ignore_ascii_case("koko") {
            return;
        }
        self.recent_apps
            .retain(|item| !item.path.eq_ignore_ascii_case(&path));
        self.recent_apps.insert(
            0,
            AppShortcut {
                name: pretty_exe_label(&file_name),
                path,
            },
        );
        if self.recent_apps.len() > 8 {
            self.recent_apps.truncate(8);
        }
    }

    /// Updates idle duration, clock, vitals, screen time, running AI apps, and Codex quota.
    pub fn on_heartbeat(
        &mut self,
        idle_ms: u32,
        local_now: LocalDateTime,
        vitals: SystemVitals,
        foreground_exe: Option<&str>,
        running_ai: HashSet<String>,
        codex_quota_pct: Option<u8>,
    ) {
        let now = Instant::now();
        let elapsed_s = now.duration_since(self.last_screen_tick).as_secs().min(10) as u32;
        self.last_screen_tick = now;

        let today = local_now.date_key();
        if self.store.screen_date != today {
            self.store.screen_date = today;
            self.store.screen_time.clear();
        }

        self.running_ai_apps = running_ai;
        if codex_quota_pct.is_some() {
            self.codex_quota_pct = codex_quota_pct;
        }

        if idle_ms < SLEEP_IDLE_MS && elapsed_s > 0 {
            if let Some(path) = foreground_exe {
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !stem.is_empty() && !stem.eq_ignore_ascii_case("koko") {
                    let label = pretty_exe_label(stem);
                    let is_ai = classify_ai_app(stem).is_some();
                    self.add_screen_time(&label, elapsed_s, is_ai);
                }
            }
            // Also credit running CLI/background AI tools if user is active in Terminal/IDE.
            for ai_name in &self.running_ai_apps.clone() {
                if !self
                    .store
                    .screen_time
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(ai_name))
                {
                    self.add_screen_time(ai_name, elapsed_s, true);
                }
            }
        }

        if now.duration_since(self.last_save_tick) >= Duration::from_secs(30) {
            self.last_save_tick = now;
            self.store.save();
        }

        let was_sleeping = self.user_idle_ms >= SLEEP_IDLE_MS;
        self.user_idle_ms = idle_ms;
        self.now_local = local_now;
        self.vitals = vitals;
        if was_sleeping && idle_ms < 1_500 {
            self.pet.set_context_mood(Mood::Curious);
        }
        if self.is_visible {
            self.pet.trigger_idle_heartbeat(self.is_hovered);
        }
        self.sync_contextual_mood();
        self.reset_clock();
    }

    fn add_screen_time(&mut self, name: &str, secs: u32, is_ai: bool) {
        if let Some(entry) = self
            .store
            .screen_time
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(name))
        {
            entry.secs = entry.secs.saturating_add(secs);
            entry.is_ai |= is_ai;
        } else {
            self.store.screen_time.push(ScreenTimeEntry {
                name: name.to_string(),
                secs,
                is_ai,
            });
        }
    }

    /// Updates pet gaze from global desktop cursor when doing an autonomous cursor peek.
    pub fn on_global_cursor(&mut self, norm_x: f32, norm_y: f32) {
        if !self.is_hovered && self.pet.wants_global_cursor() {
            self.pet.look_toward(norm_x, norm_y);
        }
    }

    /// Handles cursor movement over the island in canvas DIP coordinates.
    pub fn on_mouse_move(&mut self, x_dip: f32, y_dip: f32) {
        let layout = self.layout();
        if !self.is_hovered {
            self.is_hovered = true;
            self.hover_glow.target = 1.0;
            self.reset_clock();
        }
        let norm_x = (x_dip - layout.pet_center_x) / 60.0;
        let norm_y = (y_dip - layout.pet_center_y) / 36.0;
        self.pet.look_toward(norm_x, norm_y);
        self.sync_contextual_mood();
    }

    /// Relaxes hover glow and pet gaze when cursor leaves the island.
    pub fn on_mouse_leave(&mut self) {
        if self.is_hovered {
            self.is_hovered = false;
            self.hover_glow.target = 0.0;
            self.pet.relax_gaze();
            self.sync_contextual_mood();
            self.reset_clock();
        }
    }

    /// Handles left-click at `(x_dip, y_dip)` in canvas DIP coordinates.
    pub fn on_left_click(&mut self, x_dip: f32, y_dip: f32) -> UiAction {
        let layout = self.layout();
        let zone = layout.hit_test(
            self.mode,
            self.active_tab,
            self.media.has_track(),
            x_dip,
            y_dip,
        );

        let leaving_input = !matches!(
            zone,
            HitZone::TodoInput | HitZone::CalNoteInput | HitZone::WeatherCityInput
        ) && self.active_input.is_some();
        if leaving_input {
            self.active_input = None;
        }

        let action = match zone {
            HitZone::None | HitZone::Island => {
                if self.mode == IslandMode::Collapsed && zone == HitZone::Island {
                    if self.has_active_notif_toast() {
                        self.active_notif_toast = None;
                        self.active_tab = IslandTab::Notif;
                    }
                    self.set_mode(IslandMode::Expanded);
                }
                UiAction::None
            }
            HitZone::Pet => {
                self.malfunction_until = None;
                self.pet.on_pet();
                self.logger.push("petted koko");
                self.reset_clock();
                UiAction::None
            }
            HitZone::AmbientButton => {
                self.toggle_ambient_light();
                UiAction::None
            }
            HitZone::LockButton => {
                self.toggle_lock();
                UiAction::None
            }
            HitZone::ReorientButton => {
                self.reset_saved_position();
                self.pet.on_pet();
                UiAction::ReorientPosition
            }
            HitZone::CollapseButton => {
                self.active_input = None;
                self.set_mode(IslandMode::Collapsed);
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::HomeStyle(idx) => {
                let style = match idx {
                    1 => CollapsedStyle::EyesOnly,
                    2 => CollapsedStyle::ThinBar,
                    _ => CollapsedStyle::Standard,
                };
                self.set_collapsed_style(style);
                UiAction::None
            }
            HitZone::Tab(tab) => {
                self.active_tab = tab;
                self.active_input = None;
                self.reset_clock();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::MediaPrev => UiAction::Media(MediaCommand::PrevTrack),
            HitZone::MediaPlayPause => UiAction::Media(MediaCommand::TogglePlayPause),
            HitZone::MediaNext => UiAction::Media(MediaCommand::NextTrack),
            HitZone::HomeStartFocus => {
                self.focus.start_minutes(self.store.focus_minutes);
                self.active_tab = IslandTab::Focus;
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::HomeBreathe => {
                self.breathe.toggle();
                self.active_tab = IslandTab::Focus;
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::StatToggle(idx) => {
                if idx < 5 {
                    self.store.metrics_enabled[idx] = !self.store.metrics_enabled[idx];
                    self.store.save();
                    self.sync_targets();
                    self.reset_clock();
                }
                UiAction::None
            }
            HitZone::StatPillToggle => {
                self.store.stats_in_pill = !self.store.stats_in_pill;
                self.store.save();
                self.sync_targets();
                self.reset_clock();
                UiAction::None
            }
            HitZone::WeatherToggle => {
                self.store.weather_enabled = !self.store.weather_enabled;
                self.store.save();
                self.sync_targets();
                UiAction::ConfigureWeather {
                    enabled: self.store.weather_enabled,
                    city: self.store.weather_city.clone(),
                }
            }
            HitZone::WeatherPillToggle => {
                self.store.weather_in_pill = !self.store.weather_in_pill;
                self.store.save();
                self.sync_targets();
                self.reset_clock();
                UiAction::None
            }
            HitZone::WeatherRefresh => UiAction::RefreshWeather,
            HitZone::WeatherCityInput => {
                self.active_input = Some(InputTarget::WeatherCity);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::WeatherCityApply => {
                self.commit_weather_city_draft();
                UiAction::ConfigureWeather {
                    enabled: self.store.weather_enabled,
                    city: self.store.weather_city.clone(),
                }
            }
            HitZone::AiViewToggle(view) => {
                self.ai_sub_view = view;
                UiAction::None
            }
            HitZone::AiBudget(idx) => {
                if let Some(&mins) = AI_BUDGET_PRESETS_MIN.get(idx) {
                    self.store.ai_budget_minutes = mins;
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::NotifPopupToggle => {
                self.store.notif_popup_enabled = !self.store.notif_popup_enabled;
                self.store.save();
                UiAction::None
            }
            HitZone::NotifClearAll => {
                self.notifications.items.clear();
                self.active_notif_toast = None;
                UiAction::ClearNotifications
            }
            HitZone::NotifDismiss(row) => {
                if row < self.notifications.items.len() {
                    let removed = self.notifications.items.remove(row);
                    return UiAction::DismissNotification(removed.id);
                }
                UiAction::None
            }
            HitZone::ClipCaptureToggle => {
                self.clipboard_capture_enabled = !self.clipboard_capture_enabled;
                UiAction::None
            }
            HitZone::ClipClearAll => {
                self.clipboard_items.clear();
                self.clip_page = 0;
                UiAction::None
            }
            HitZone::ClipCopy(row) => {
                let idx = self.clip_page * 4 + row;
                if let Some(entry) = self.clipboard_items.get(idx) {
                    let text = entry.text.clone();
                    self.clip_copied_flash_until = Some(Instant::now() + Duration::from_secs(2));
                    self.pet.on_pet();
                    return UiAction::CopyClipboard(text);
                }
                UiAction::None
            }
            HitZone::ClipPrevPage => {
                self.clip_page = self.clip_page.saturating_sub(1);
                UiAction::None
            }
            HitZone::ClipNextPage => {
                let total_pages = self.clip_total_pages();
                if self.clip_page + 1 < total_pages {
                    self.clip_page += 1;
                }
                UiAction::None
            }
            HitZone::FocusPreset(idx) => {
                if let Some(&mins) = FOCUS_PRESETS_MIN.get(idx) {
                    self.focus.set_minutes(mins);
                    self.store.focus_minutes = mins;
                    self.store.save();
                }
                self.sync_targets();
                self.reset_clock();
                UiAction::None
            }
            HitZone::FocusMinus => {
                self.focus.adjust_minutes(-5);
                self.store.focus_minutes = self.focus.duration_secs / 60;
                self.store.save();
                self.reset_clock();
                UiAction::None
            }
            HitZone::FocusPlus => {
                self.focus.adjust_minutes(5);
                self.store.focus_minutes = self.focus.duration_secs / 60;
                self.store.save();
                self.reset_clock();
                UiAction::None
            }
            HitZone::FocusToggle => {
                self.focus.toggle();
                self.sync_targets();
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::FocusReset => {
                self.focus.reset();
                self.sync_targets();
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::BreatheToggle => {
                self.breathe.toggle();
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::TodoInput => {
                self.active_input = Some(InputTarget::Todo);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::TodoAddBtn => {
                self.commit_todo_draft();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::TodoPreset(idx) => {
                if let Some(&text) = TODO_PRESETS.get(idx) {
                    self.add_todo(text.to_string());
                }
                UiAction::None
            }
            HitZone::TodoToggle(row) => {
                let idx = self.todo_page * 4 + row;
                if let Some(item) = self.store.todos.get_mut(idx) {
                    item.done = !item.done;
                    if item.done {
                        self.pet.on_pet();
                    }
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::TodoDelete(row) => {
                let idx = self.todo_page * 4 + row;
                if idx < self.store.todos.len() {
                    self.store.todos.remove(idx);
                    self.clamp_todo_page();
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::TodoPrevPage => {
                self.todo_page = self.todo_page.saturating_sub(1);
                UiAction::None
            }
            HitZone::TodoNextPage => {
                let total_pages = self.todo_total_pages();
                if self.todo_page + 1 < total_pages {
                    self.todo_page += 1;
                }
                UiAction::None
            }
            HitZone::TodoClearDone => {
                self.store.todos.retain(|t| !t.done);
                self.clamp_todo_page();
                self.store.save();
                UiAction::None
            }
            HitZone::CalPrevMonth => {
                self.shift_calendar_month(-1);
                UiAction::None
            }
            HitZone::CalNextMonth => {
                self.shift_calendar_month(1);
                UiAction::None
            }
            HitZone::CalDayCell(cell_idx) => {
                if let Some(day) = self.calendar_cell_day(cell_idx) {
                    self.cal_selected_day = day;
                }
                UiAction::None
            }
            HitZone::CalNoteInput => {
                self.active_input = Some(InputTarget::CalendarNote);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::CalNoteAddBtn => {
                self.commit_cal_note_draft();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::CalNoteDelete(row) => {
                let matching: Vec<usize> = self
                    .selected_day_events()
                    .into_iter()
                    .map(|(idx, _)| idx)
                    .collect();
                if let Some(&remove_idx) = matching.get(row) {
                    self.store.cal_events.remove(remove_idx);
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::CalQuickNote(idx) => {
                if let Some(&note) = CAL_QUICK_NOTES.get(idx) {
                    self.add_cal_event(note.to_string());
                }
                UiAction::None
            }
            HitZone::AppToggleRecent => {
                self.store.recent_capture_enabled = !self.store.recent_capture_enabled;
                if !self.store.recent_capture_enabled {
                    self.recent_apps.clear();
                }
                self.store.save();
                UiAction::None
            }
            HitZone::AppPinLast => {
                if let Some(recent) = self.recent_apps.first().cloned() {
                    if !self
                        .store
                        .fav_apps
                        .iter()
                        .any(|a| a.path.eq_ignore_ascii_case(&recent.path))
                    {
                        self.store.fav_apps.insert(0, recent);
                        self.store.save();
                    }
                }
                UiAction::None
            }
            HitZone::AppLaunch(idx) => {
                let tiles = self.visible_app_tiles();
                if let Some(tile) = tiles.get(idx) {
                    self.pet.on_pet();
                    return UiAction::LaunchApp(tile.path.clone());
                }
                UiAction::None
            }
            HitZone::AppToggleFav(idx) => {
                let tiles = self.visible_app_tiles();
                if let Some(tile) = tiles.get(idx) {
                    if tile.is_fav {
                        if let Some(pos) = self
                            .store
                            .fav_apps
                            .iter()
                            .position(|a| a.path.eq_ignore_ascii_case(&tile.path))
                        {
                            self.store.fav_apps.remove(pos);
                        }
                    } else {
                        self.store.fav_apps.push(AppShortcut {
                            name: tile.name.clone(),
                            path: tile.path.clone(),
                        });
                    }
                    self.store.save();
                }
                UiAction::None
            }
        };

        if leaving_input && !matches!(action, UiAction::EnableKeyboardInput(true)) {
            return UiAction::EnableKeyboardInput(false);
        }
        action
    }

    /// Handles a typed character when an inline input field is focused.
    pub fn on_char_input(&mut self, ch: char) {
        let Some(target) = self.active_input else {
            return;
        };
        if ch.is_control() {
            return;
        }
        let buf = match target {
            InputTarget::Todo => &mut self.todo_draft,
            InputTarget::CalendarNote => &mut self.cal_note_draft,
            InputTarget::WeatherCity => &mut self.weather_city_draft,
        };
        if buf.chars().count() < 42 {
            buf.push(ch);
        }
    }

    /// Handles Backspace, Enter, and Escape during inline text entry.
    pub fn on_key_action(&mut self, vk: u16) -> UiAction {
        let Some(target) = self.active_input else {
            return UiAction::None;
        };
        match vk {
            0x08 => {
                let buf = match target {
                    InputTarget::Todo => &mut self.todo_draft,
                    InputTarget::CalendarNote => &mut self.cal_note_draft,
                    InputTarget::WeatherCity => &mut self.weather_city_draft,
                };
                buf.pop();
                UiAction::None
            }
            0x0D => {
                self.active_input = None;
                match target {
                    InputTarget::Todo => {
                        self.commit_todo_draft();
                        UiAction::EnableKeyboardInput(false)
                    }
                    InputTarget::CalendarNote => {
                        self.commit_cal_note_draft();
                        UiAction::EnableKeyboardInput(false)
                    }
                    InputTarget::WeatherCity => {
                        self.commit_weather_city_draft();
                        UiAction::ConfigureWeather {
                            enabled: self.store.weather_enabled,
                            city: self.store.weather_city.clone(),
                        }
                    }
                }
            }
            0x1B => {
                self.active_input = None;
                UiAction::EnableKeyboardInput(false)
            }
            _ => UiAction::None,
        }
    }

    /// Clears inline text input focus (e.g. on `WM_KILLFOCUS`).
    pub fn clear_input_focus(&mut self) {
        self.active_input = None;
    }

    /// Saves a custom window position to persistent storage.
    pub fn set_saved_position(&mut self, x: i32, y: i32) {
        self.store.window_pos = Some((x, y));
        self.store.save();
    }

    /// Resets saved window position back to top-center.
    pub fn reset_saved_position(&mut self) {
        self.store.window_pos = None;
        self.store.save();
    }

    pub fn clip_total_pages(&self) -> usize {
        self.clipboard_items.len().div_ceil(4).max(1)
    }

    fn commit_weather_city_draft(&mut self) {
        self.store.weather_city = self.weather_city_draft.trim().to_string();
        self.store.weather_enabled = true;
        self.store.save();
    }

    fn commit_todo_draft(&mut self) {
        let text = self.todo_draft.trim().to_string();
        self.todo_draft.clear();
        if !text.is_empty() {
            self.add_todo(text);
        }
    }

    fn add_todo(&mut self, text: String) {
        self.store.todos.insert(0, TodoItem { done: false, text });
        self.todo_page = 0;
        self.store.save();
        self.pet.on_pet();
    }

    pub fn todo_total_pages(&self) -> usize {
        self.store.todos.len().div_ceil(4).max(1)
    }

    fn clamp_todo_page(&mut self) {
        let max_page = self.todo_total_pages().saturating_sub(1);
        if self.todo_page > max_page {
            self.todo_page = max_page;
        }
    }

    fn commit_cal_note_draft(&mut self) {
        let note = self.cal_note_draft.trim().to_string();
        self.cal_note_draft.clear();
        if !note.is_empty() {
            self.add_cal_event(note);
        }
    }

    fn add_cal_event(&mut self, note: String) {
        self.store.cal_events.push(CalEvent {
            year: self.cal_view_year,
            month: self.cal_view_month,
            day: self.cal_selected_day,
            note,
        });
        self.store.save();
        self.pet.on_pet();
    }

    fn shift_calendar_month(&mut self, delta: i32) {
        let total = self.cal_view_year * 12 + (self.cal_view_month as i32 - 1) + delta;
        self.cal_view_year = total.div_euclid(12);
        self.cal_view_month = (total.rem_euclid(12) + 1) as u8;
        let dim = days_in_month(self.cal_view_year, self.cal_view_month);
        if self.cal_selected_day > dim {
            self.cal_selected_day = dim;
        }
    }

    pub fn calendar_cell_day(&self, cell_idx: usize) -> Option<u8> {
        let first_wd = first_weekday_mon0(self.cal_view_year, self.cal_view_month) as usize;
        let dim = days_in_month(self.cal_view_year, self.cal_view_month) as usize;
        if cell_idx >= first_wd && cell_idx < first_wd + dim {
            Some((cell_idx - first_wd + 1) as u8)
        } else {
            None
        }
    }

    pub fn toggle_mode(&mut self) {
        let next = match self.mode {
            IslandMode::Collapsed => IslandMode::Expanded,
            IslandMode::Expanded => IslandMode::Collapsed,
        };
        self.set_mode(next);
    }

    /// Updates collapsed appearance style (`Standard`, `EyesOnly`, `ThinBar`).
    pub fn set_collapsed_style(&mut self, style: CollapsedStyle) {
        self.store.collapsed_style = style;
        self.thin_peek_active = false;
        self.thin_leave_at = None;
        self.store.save();
        self.sync_targets();
        self.reset_clock();
    }

    /// Toggles drag-lock state.
    pub fn toggle_lock(&mut self) {
        self.store.is_locked = !self.store.is_locked;
        self.store.save();
        self.pet.on_pet();
        self.reset_clock();
    }

    /// Handles cursor proximity when in `ThinBar` minimized mode.
    pub fn on_thin_proximity(&mut self, near: bool) {
        if self.mode != IslandMode::Collapsed || self.store.collapsed_style != CollapsedStyle::ThinBar {
            return;
        }
        if near {
            self.thin_leave_at = None;
            if !self.thin_peek_active {
                self.thin_peek_active = true;
                self.sync_targets();
                self.reset_clock();
            }
        } else if self.thin_peek_active && self.thin_leave_at.is_none() {
            self.thin_leave_at = Some(Instant::now() + Duration::from_millis(380));
            self.reset_clock();
        }
    }

    pub fn set_mode(&mut self, mode: IslandMode) {
        self.mode = mode;
        if mode == IslandMode::Collapsed {
            self.thin_peek_active = false;
            self.thin_leave_at = None;
        }
        self.sync_targets();
        self.logger.push(match mode {
            IslandMode::Collapsed => "island collapsed",
            IslandMode::Expanded => "island expanded",
        });
        self.reset_clock();
    }

    fn sync_targets(&mut self) {
        if self.mode == IslandMode::Expanded {
            self.width.target = EXPANDED_W_DIP;
            self.height.target = EXPANDED_H_DIP;
            self.radius.target = EXPANDED_RADIUS_DIP;
        } else if self.has_active_notif_toast() {
            self.width.target = COLLAPSED_NOTIF_W_DIP;
            self.height.target = COLLAPSED_MEDIA_H_DIP;
            self.radius.target = COLLAPSED_MEDIA_RADIUS_DIP;
        } else if self.store.collapsed_style == CollapsedStyle::ThinBar && !self.thin_peek_active {
            self.width.target = THIN_BAR_W_DIP;
            self.height.target = THIN_BAR_H_DIP;
            self.radius.target = THIN_BAR_RADIUS_DIP;
        } else if self.store.collapsed_style == CollapsedStyle::EyesOnly {
            self.width.target = COLLAPSED_EYES_W_DIP;
            self.height.target = COLLAPSED_EYES_H_DIP;
            self.radius.target = COLLAPSED_EYES_RADIUS_DIP;
        } else if self.media.has_track() {
            self.width.target = COLLAPSED_MEDIA_W_DIP;
            self.height.target = COLLAPSED_MEDIA_H_DIP;
            self.radius.target = COLLAPSED_MEDIA_RADIUS_DIP;
        } else if self.focus.running {
            self.width.target = COLLAPSED_FOCUS_W_DIP;
            self.height.target = COLLAPSED_FOCUS_H_DIP;
            self.radius.target = COLLAPSED_FOCUS_RADIUS_DIP;
        } else if self.store.stats_in_pill {
            let count = self.store.metrics_enabled.iter().filter(|&&b| b).count();
            self.width.target = collapsed_metrics_width(count);
            self.height.target = if count > 0 {
                COLLAPSED_MEDIA_H_DIP
            } else {
                COLLAPSED_H_DIP
            };
            self.radius.target = self.height.target * 0.5;
        } else if self.store.weather_in_pill && matches!(self.weather, WeatherState::Ready(_)) {
            self.width.target = COLLAPSED_WEATHER_W_DIP;
            self.height.target = COLLAPSED_MEDIA_H_DIP;
            self.radius.target = COLLAPSED_MEDIA_RADIUS_DIP;
        } else {
            self.width.target = COLLAPSED_W_DIP;
            self.height.target = COLLAPSED_H_DIP;
            self.radius.target = COLLAPSED_RADIUS_DIP;
        }
    }

    fn sync_contextual_mood(&mut self) {
        let now = Instant::now();
        let target_mood = if self.malfunction_until.is_some_and(|until| now < until) {
            Mood::Angry
        } else if self.breathe.active {
            Mood::Calm
        } else if self.focus.running {
            Mood::Focused
        } else if self.media.is_playing {
            match classify_song_sentiment(&self.media.title, &self.media.artist, &self.lyrics) {
                SongSentiment::Happy => Mood::Happy,
                SongSentiment::Sad => Mood::Sad,
                SongSentiment::Energetic => Mood::Excited,
                SongSentiment::Neutral => {
                    if self.is_hovered {
                        Mood::Curious
                    } else {
                        Mood::Calm
                    }
                }
            }
        } else if self.is_hovered || self.has_active_notif_toast() {
            Mood::Curious
        } else if self.user_idle_ms >= SLEEP_IDLE_MS {
            Mood::Sleepy
        } else if self.user_idle_ms >= BORED_IDLE_MS {
            Mood::Bored
        } else {
            Mood::Focused
        };

        self.pet.set_context_mood(target_mood);
    }

    pub fn pet_koko(&mut self) {
        self.is_visible = true;
        self.malfunction_until = None;
        self.pet.on_pet();
        self.logger.push("petted koko via tray");
        self.reset_clock();
    }

    pub fn toggle_visibility(&mut self) {
        self.is_visible = !self.is_visible;
        if !self.is_visible {
            self.is_hovered = false;
            self.active_input = None;
            self.hover_glow.target = 0.0;
        }
        self.reset_clock();
    }
}

/// Returns the number of days in `(year, month)` for Gregorian dates.
pub fn days_in_month(year: i32, month: u8) -> u8 {
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap { 29 } else { 28 },
        _ => 30,
    }
}

/// Returns Monday-based weekday `0..6` (0 = Mon, 6 = Sun) for the 1st of `(year, month)`.
pub fn first_weekday_mon0(year: i32, month: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    if month < 3 {
        y -= 1;
    }
    let m_idx = (month.clamp(1, 12) - 1) as usize;
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[m_idx] + 1).rem_euclid(7);
    ((sun0 + 6) % 7) as u8
}

/// Short month name.
pub fn month_name(month: u8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "---",
    }
}

fn hsl_to_rgb(h_deg: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = ((h_deg % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r1 + m, g1 + m, b1 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_gregorian_calendar_dates() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(first_weekday_mon0(2026, 12), 1);
    }
}
