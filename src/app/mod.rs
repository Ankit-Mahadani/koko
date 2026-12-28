//! Application state, screen time, AI usage, notifications, clipboard, focus, weather, and springs.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::chess::{ChessGame, ChessOutcome};
use crate::games::{Game2048, GridDir, SnakeGame, SnakeSummary};
use crate::pet::{Mood, PetState, SpeechContext};
use crate::providers::audio::{
    adjust_system_volume, list_output_devices, toggle_system_mute, AudioLevelSnapshot,
    AudioOutputDevice, MasterVolumeSnapshot,
};
use crate::providers::dev::DevSnapshot;
use crate::providers::hud::{HudKind, SystemHudEvent};
use crate::providers::agent::{resolve_allowed_app, AgentAction, AgentSnapshot, AgentStatus};
use crate::providers::net::DownloadBanner;
use crate::providers::lyrics::{
    active_lines_at, classify_song_sentiment, LyricsData, LyricsState, SongSentiment,
};
use crate::providers::metrics::{MetricKind, MetricsSnapshot};
use crate::providers::notifications::{NotificationSnapshot, ToastItem};
use crate::providers::privacy::PrivacySnapshot;
use crate::providers::screentime::{
    classify_ai_app, classify_game_app, format_tokens_short, pretty_exe_label, OpenCodeTodayStats,
};
use crate::providers::updater::{
    local_build_rev, UpdateState, LOCAL_VERSION, RELEASES_PAGE_URL,
};
use crate::providers::voice::SituationalSfx;
use crate::providers::weather::WeatherState;
use crate::providers::{MediaCommand, MediaSnapshot};
use crate::render::Spring;
use crate::settings::{
    parse_ymd_days, ymd_to_days, AmbientStyle, AppShortcut, CalEvent, CollapsedStyle,
    CustomPetSkin, CustomSkinShape, CustomThemePreset, DailyScreenEntry, InteractionFreq,
    KokoStore, RingLogger, ScreenTimeEntry, TodoItem, STYLE_PALETTE, THEME_BG_PALETTE,
};
use crate::ui::{
    collapsed_metrics_width, AiSubView, DockSubView, FocusSubView, GamesSubView, HitZone,
    IslandLayout, IslandMode, IslandTab, ScreenTimeRange, SystemSubView, CAL_QUICK_NOTES,
    COLLAPSED_EYES_H_DIP, COLLAPSED_EYES_RADIUS_DIP, COLLAPSED_EYES_W_DIP, COLLAPSED_FOCUS_H_DIP,
    COLLAPSED_FOCUS_RADIUS_DIP, COLLAPSED_FOCUS_W_DIP, COLLAPSED_H_DIP, COLLAPSED_MEDIA_H_DIP,
    COLLAPSED_MEDIA_RADIUS_DIP, COLLAPSED_MEDIA_W_DIP, COLLAPSED_NOTIF_W_DIP,
    COLLAPSED_RADIUS_DIP, COLLAPSED_W_DIP, COLLAPSED_WEATHER_W_DIP, EXPANDED_H_DIP,
    EXPANDED_RADIUS_DIP, EXPANDED_W_DIP, THIN_BAR_H_DIP, THIN_BAR_RADIUS_DIP, THIN_BAR_W_DIP,
    TODO_PRESETS,
};

const BORED_IDLE_MS: u32 = 18_000;
const SLEEP_IDLE_MS: u32 = 60_000;
const FOCUS_PRESETS_MIN: [u32; 3] = [15, 25, 45];
const AI_BUDGET_PRESETS_MIN: [u32; 3] = [60, 120, 240];
const MEME_SFX_COOLDOWN: Duration = Duration::from_secs(600);
const MIN_ANY_SFX_GAP: Duration = Duration::from_secs(20);
const MAX_AUDIO_DURATION: Duration = Duration::from_secs(5);

/// Active inline custom creator mode inside `Sys -> Settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatorKind {
    Skin,
    Theme,
}

/// Active inline text input target inside the expanded island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTarget {
    Todo,
    CalendarNote,
    WeatherCity,
    UserName,
    DevRepo,
    CustomStyleName,
    AgentPrompt,
}

/// Queued audio cue played by `platform/mod.rs` via `VoiceSpeaker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioCue {
    HusSfx,
    OnboardingMusic,
    Situational(SituationalSfx),
    Speak(String),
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
    RefreshDev,
    DismissNotification(u32),
    ClearNotifications,
    CopyClipboard(String),
    ReorientPosition,
    OpenSoundSettings,
    OpenSettingsWindow,
    OpenAppSearch,
    OpenShelfConverter,
    InstallUpdate,
    RecheckUpdate,
    OpenUrl(String),
    AgentDownload,
    AgentUnload,
    AgentAsk(String),
    AgentMicToggle,
    AgentSetVolume(u32),
    AgentSetMute(bool),
    RunShellCommand(String),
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

/// Single clipboard entry stored in memory and persisted for 7 days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEntry {
    pub text: String,
    pub time_label: String,
    pub kind: crate::providers::clipboard::ClipKind,
    pub ts_secs: u64,
}

/// Single dropped file item stored in memory for the drag-and-drop shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub name: String,
    pub path: String,
}

const MAX_BOUNCE_STARS: usize = 24;

/// Single bouncing star inside Star Catcher.
#[derive(Debug, Clone)]
pub struct BouncingStar {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub is_golden: bool,
    pub bounce_cd: f32,
}

/// Endless mouse-steered bouncing Star Catcher mini-game (every bounce doubles stars!).
#[derive(Debug, Clone)]
pub struct StarCatchGame {
    pub active: bool,
    pub score: u32,
    pub paddle_x: f32,
    pub stars: Vec<BouncingStar>,
    prng: u32,
}

impl Default for StarCatchGame {
    fn default() -> Self {
        Self {
            active: false,
            score: 0,
            paddle_x: 0.5,
            stars: vec![BouncingStar {
                x: 0.5,
                y: 0.16,
                vx: 0.36,
                vy: 0.50,
                is_golden: false,
                bounce_cd: 0.0,
            }],
            prng: 0xC0FF_EE42,
        }
    }
}

impl StarCatchGame {
    pub fn start(&mut self) {
        self.active = true;
        self.score = 0;
        self.paddle_x = 0.5;
        self.stars.clear();
        self.stars.push(BouncingStar {
            x: 0.45,
            y: 0.14,
            vx: 0.36,
            vy: 0.52,
            is_golden: false,
            bounce_cd: 0.25,
        });
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        x
    }

    pub fn step(&mut self, dt: f32) -> Option<u32> {
        if !self.active {
            return None;
        }
        let dt = dt.clamp(0.0, 0.05);
        let mut clones: Vec<BouncingStar> = Vec::new();
        let current_count = self.stars.len();

        let mut i = 0;
        while i < self.stars.len() {
            let mut bounced = false;
            {
                let st = &mut self.stars[i];
                st.bounce_cd = (st.bounce_cd - dt).max(0.0);
                st.vy += 0.28 * dt;
                st.x += st.vx * dt;
                st.y += st.vy * dt;

                if st.x <= 0.04 {
                    st.x = 0.04;
                    st.vx = st.vx.abs().max(0.24);
                    bounced = true;
                } else if st.x >= 0.96 {
                    st.x = 0.96;
                    st.vx = -st.vx.abs().max(0.24);
                    bounced = true;
                }

                if st.y <= 0.06 {
                    st.y = 0.06;
                    st.vy = st.vy.abs().max(0.32);
                    bounced = true;
                }

                if st.y >= 0.80
                    && st.y <= 0.96
                    && st.vy > 0.0
                    && (st.x - self.paddle_x).abs() <= 0.16
                {
                    st.y = 0.79;
                    self.score = self.score.saturating_add(if st.is_golden { 3 } else { 1 });
                    let deflect = (st.x - self.paddle_x) * 1.45;
                    st.vx = (st.vx + deflect).clamp(-0.78, 0.78);
                    if st.vx.abs() < 0.18 {
                        st.vx = if st.vx >= 0.0 { 0.24 } else { -0.24 };
                    }
                    st.vy = -0.62;
                    bounced = true;
                }
            }

            if self.stars[i].y > 1.04 {
                self.stars.swap_remove(i);
                continue;
            }

            if bounced
                && self.stars[i].bounce_cd <= 0.0
                && current_count + clones.len() < MAX_BOUNCE_STARS
            {
                let r = self.next_rand();
                self.stars[i].bounce_cd = 0.55;
                let base = &self.stars[i];
                clones.push(BouncingStar {
                    x: (base.x + if base.vx >= 0.0 { -0.02 } else { 0.02 }).clamp(0.05, 0.95),
                    y: base.y,
                    vx: (-base.vx * 0.92).clamp(-0.76, 0.76),
                    vy: (base.vy * 0.95),
                    is_golden: (r % 5) == 0,
                    bounce_cd: 0.55,
                });
            }
            i += 1;
        }

        self.stars.extend(clones);

        if self.stars.is_empty() {
            self.active = false;
            return Some(self.score);
        }
        None
    }
}

/// Interactive 3x3 Tic-Tac-Toe duel (`Player = X`, `Koko = O`).
#[derive(Debug, Clone)]
pub struct TicTacToeGame {
    pub board: [Option<bool>; 9],
    pub your_wins: u32,
    pub koko_wins: u32,
    pub draws: u32,
    pub outcome: Option<Option<bool>>,
    pub koko_think_at: Option<Instant>,
    prng: u32,
}

impl Default for TicTacToeGame {
    fn default() -> Self {
        Self {
            board: [None; 9],
            your_wins: 0,
            koko_wins: 0,
            draws: 0,
            outcome: None,
            koko_think_at: None,
            prng: 0x5A17_BEEF,
        }
    }
}

impl TicTacToeGame {
    pub fn reset_board(&mut self) {
        self.board = [None; 9];
        self.outcome = None;
        self.koko_think_at = None;
    }

    /// Plays player `X` at `cell`; returns `Some(outcome)` if finished, else schedules Koko `O`.
    pub fn player_move(&mut self, cell: usize) -> Option<Option<bool>> {
        if cell >= 9 || self.outcome.is_some() || self.koko_think_at.is_some() || self.board[cell].is_some() {
            return None;
        }
        self.board[cell] = Some(true);
        if let Some(res) = check_ttt_winner(&self.board) {
            self.finish(res);
            return Some(res);
        }
        self.koko_think_at = Some(Instant::now() + Duration::from_millis(320));
        None
    }

    /// Runs Koko's `O` move once think timer elapses; returns `Some(outcome)` when finished.
    pub fn step(&mut self, now: Instant) -> Option<Option<bool>> {
        let due = self.koko_think_at?;
        if now < due {
            return None;
        }
        self.koko_think_at = None;
        if self.outcome.is_some() {
            return None;
        }
        if let Some(pick) = self.pick_koko_cell() {
            self.board[pick] = Some(false);
        }
        if let Some(res) = check_ttt_winner(&self.board) {
            self.finish(res);
            return Some(res);
        }
        None
    }

    fn finish(&mut self, res: Option<bool>) {
        self.outcome = Some(res);
        match res {
            Some(true) => self.your_wins = self.your_wins.saturating_add(1),
            Some(false) => self.koko_wins = self.koko_wins.saturating_add(1),
            None => self.draws = self.draws.saturating_add(1),
        }
    }

    fn pick_koko_cell(&mut self) -> Option<usize> {
        // Win if possible, else block player win, else take center / random open square.
        if let Some(c) = find_winning_cell(&self.board, false) {
            return Some(c);
        }
        if let Some(c) = find_winning_cell(&self.board, true) {
            return Some(c);
        }
        if self.board[4].is_none() {
            return Some(4);
        }
        let open: Vec<usize> = (0..9).filter(|&i| self.board[i].is_none()).collect();
        if open.is_empty() {
            return None;
        }
        self.prng ^= self.prng << 13;
        self.prng ^= self.prng >> 17;
        self.prng ^= self.prng << 5;
        Some(open[(self.prng as usize) % open.len()])
    }
}

fn check_ttt_winner(b: &[Option<bool>; 9]) -> Option<Option<bool>> {
    const LINES: [[usize; 3]; 8] = [
        [0, 1, 2],
        [3, 4, 5],
        [6, 7, 8],
        [0, 3, 6],
        [1, 4, 7],
        [2, 5, 8],
        [0, 4, 8],
        [2, 4, 6],
    ];
    for [a, c, d] in LINES {
        if b[a].is_some() && b[a] == b[c] && b[c] == b[d] {
            return Some(b[a]);
        }
    }
    if b.iter().all(|cell| cell.is_some()) {
        Some(None)
    } else {
        None
    }
}

fn find_winning_cell(b: &[Option<bool>; 9], player: bool) -> Option<usize> {
    for idx in 0..9 {
        if b[idx].is_none() {
            let mut copy = *b;
            copy[idx] = Some(player);
            if check_ttt_winner(&copy) == Some(Some(player)) {
                return Some(idx);
            }
        }
    }
    None
}

/// Phase state for the Reflex Duel game against Koko.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionPhase {
    Idle,
    Waiting(Instant),
    Go(Instant),
    TooSoon,
    Result {
        your_ms: u32,
        koko_ms: u32,
        won: bool,
    },
}

/// Reflex timing duel against Koko (`Ready -> Wait -> Green CLICK!`).
#[derive(Debug, Clone)]
pub struct ReactionGame {
    pub phase: ReactionPhase,
    pub best_ms: Option<u32>,
    seed: u32,
}

impl Default for ReactionGame {
    fn default() -> Self {
        Self {
            phase: ReactionPhase::Idle,
            best_ms: None,
            seed: 0x1337_CAFE,
        }
    }
}

impl ReactionGame {
    pub fn on_click(&mut self, now: Instant) -> Option<bool> {
        match self.phase {
            ReactionPhase::Idle | ReactionPhase::TooSoon | ReactionPhase::Result { .. } => {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 17;
                self.seed ^= self.seed << 5;
                let delay_ms = 1100 + (self.seed % 1650) as u64;
                self.phase = ReactionPhase::Waiting(now + Duration::from_millis(delay_ms));
                None
            }
            ReactionPhase::Waiting(_) => {
                self.phase = ReactionPhase::TooSoon;
                Some(false)
            }
            ReactionPhase::Go(started) => {
                let your_ms = now.duration_since(started).as_millis().max(1) as u32;
                let koko_ms = 235 + (self.seed % 65);
                let won = your_ms <= koko_ms;
                self.best_ms = Some(self.best_ms.map_or(your_ms, |b| b.min(your_ms)));
                self.phase = ReactionPhase::Result {
                    your_ms,
                    koko_ms,
                    won,
                };
                Some(won)
            }
        }
    }

    pub fn step(&mut self, now: Instant) {
        if let ReactionPhase::Waiting(ready_at) = self.phase {
            if now >= ready_at {
                self.phase = ReactionPhase::Go(now);
            }
        }
    }
}

/// Obstacle inside the 2D Koko endless runner arena (`x` in `0.0..1.0`).
#[derive(Debug, Clone, Copy)]
pub struct RunnerObstacle {
    pub x: f32,
    pub kind: u8, // 0 = spike, 1 = tall crate, 2 = flying drone
}

impl RunnerObstacle {
    /// Returns normalized `(min_y, max_y, half_w)` relative to ground `0.0`.
    pub fn bounds(self) -> (f32, f32, f32) {
        match self.kind {
            1 => (0.0, 0.34, 0.028),
            2 => (0.28, 0.48, 0.032),
            _ => (0.0, 0.22, 0.026),
        }
    }
}

/// Collectible treat/star coin inside Koko Run (`+25` score).
#[derive(Debug, Clone, Copy)]
pub struct RunnerCoin {
    pub x: f32,
    pub y: f32,
}

/// Summary returned when Koko Run finishes with a collision.
#[derive(Debug, Clone, Copy)]
pub struct RunnerSummary {
    pub score: u32,
    pub treats: u32,
}

/// 2D endless cat runner mini-game (`Koko Run`) inside the Games tab.
#[derive(Debug, Clone)]
pub struct CatRunnerGame {
    pub active: bool,
    pub game_over: bool,
    pub cat_y: f32,
    pub cat_vy: f32,
    pub jumps_used: u8,
    pub speed: f32,
    pub distance: f32,
    pub treats: u32,
    pub run_phase: f32,
    pub ground_offset: f32,
    pub jump_flash: f32,
    pub obstacles: Vec<RunnerObstacle>,
    pub coins: Vec<RunnerCoin>,
    spawn_cooldown: f32,
    prng: u32,
}

impl Default for CatRunnerGame {
    fn default() -> Self {
        Self {
            active: false,
            game_over: false,
            cat_y: 0.0,
            cat_vy: 0.0,
            jumps_used: 0,
            speed: 0.44,
            distance: 0.0,
            treats: 0,
            run_phase: 0.0,
            ground_offset: 0.0,
            jump_flash: 0.0,
            obstacles: Vec::new(),
            coins: Vec::new(),
            spawn_cooldown: 0.9,
            prng: 0xCA75_1337,
        }
    }
}

impl CatRunnerGame {
    pub fn start(&mut self) {
        self.active = true;
        self.game_over = false;
        self.cat_y = 0.0;
        self.cat_vy = 0.0;
        self.jumps_used = 0;
        self.speed = 0.44;
        self.distance = 0.0;
        self.treats = 0;
        self.run_phase = 0.0;
        self.jump_flash = 0.0;
        self.obstacles.clear();
        self.coins.clear();
        self.spawn_cooldown = 0.85;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    /// Starts/restarts when idle/game-over, or triggers Jump / Double-Jump while running.
    pub fn jump_or_start(&mut self) -> bool {
        if !self.active || self.game_over {
            self.start();
            return true;
        }
        if self.jumps_used < 2 {
            self.cat_vy = if self.jumps_used == 0 { 2.38 } else { 2.15 };
            self.jumps_used += 1;
            self.jump_flash = 1.0;
            return true;
        }
        false
    }

    pub fn score(&self) -> u32 {
        (self.distance as u32).saturating_add(self.treats.saturating_mul(25))
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        x
    }

    pub fn step(&mut self, dt: f32) -> Option<RunnerSummary> {
        if !self.active || self.game_over {
            return None;
        }
        let dt = dt.clamp(0.0, 0.05);

        self.speed = (0.44 + (self.distance * 0.00055)).min(0.95);
        self.distance += self.speed * dt * 28.0;
        self.ground_offset = (self.ground_offset + self.speed * dt * 1.45) % 1.0;
        if self.cat_y <= 0.001 {
            self.run_phase = (self.run_phase + dt * self.speed * 22.0) % std::f32::consts::TAU;
        }
        self.jump_flash = (self.jump_flash - dt * 4.5).max(0.0);

        // Vertical jump physics.
        self.cat_y += self.cat_vy * dt;
        self.cat_vy -= 6.5 * dt;
        if self.cat_y <= 0.0 {
            self.cat_y = 0.0;
            self.cat_vy = 0.0;
            self.jumps_used = 0;
        } else if self.cat_y > 0.80 {
            self.cat_y = 0.80;
            self.cat_vy = self.cat_vy.min(0.0);
        }

        // Scroll obstacles and treats.
        let dx = self.speed * dt;
        for obs in &mut self.obstacles {
            obs.x -= dx;
        }
        self.obstacles.retain(|o| o.x > -0.10);

        for coin in &mut self.coins {
            coin.x -= dx;
        }

        // Spawn next obstacle & occasional treat.
        self.spawn_cooldown -= dt;
        if self.spawn_cooldown <= 0.0 {
            let r = self.next_rand();
            let kind = if self.distance < 35.0 {
                (r % 2) as u8
            } else {
                (r % 3) as u8
            };
            self.obstacles.push(RunnerObstacle { x: 1.06, kind });
            if (r % 3) != 0 {
                let coin_y = if kind == 1 { 0.48 } else if kind == 2 { 0.14 } else { 0.36 };
                self.coins.push(RunnerCoin { x: 1.16, y: coin_y });
            }
            let jitter = ((r >> 8) % 45) as f32 / 100.0;
            let base = (1.12 - (self.speed - 0.44) * 0.68).max(0.56);
            self.spawn_cooldown = base + jitter;
        }

        // Collectible check.
        let cat_x = 0.16f32;
        let cat_mid_y = self.cat_y + 0.10;
        let mut collected = 0u32;
        self.coins.retain(|c| {
            if c.x <= -0.08 {
                return false;
            }
            if (c.x - cat_x).abs() <= 0.065 && (c.y - cat_mid_y).abs() <= 0.15 {
                collected += 1;
                false
            } else {
                true
            }
        });
        if collected > 0 {
            self.treats = self.treats.saturating_add(collected);
        }

        // Collision check (forgiving hitbox).
        let cat_min_y = self.cat_y + 0.02;
        let cat_max_y = self.cat_y + 0.19;
        let hit = self.obstacles.iter().any(|obs| {
            let (omin, omax, half_w) = obs.bounds();
            (obs.x - cat_x).abs() < (half_w + 0.024) && cat_max_y > omin && cat_min_y < omax
        });
        if hit {
            self.active = false;
            self.game_over = true;
            return Some(RunnerSummary {
                score: self.score(),
                treats: self.treats,
            });
        }
        None
    }
}

/// Display row for an AI model app in the `AI` tab.
#[derive(Debug, Clone)]
pub struct AiUsageRow {
    pub name: String,
    pub is_live: bool,
    pub secs: u32,
    pub used_pct: u8,
    pub is_quota: bool,
    pub detail: Option<String>,
}

fn pct_of_budget(secs: u32, budget_secs: u64, force_nonzero_when_active: bool) -> u8 {
    if secs == 0 || budget_secs == 0 {
        return 0;
    }
    let mut pct = ((secs as u64 * 100 + budget_secs / 2) / budget_secs).min(100) as u8;
    if force_nonzero_when_active && pct == 0 {
        pct = 1;
    }
    pct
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
    pub sys_sub_view: SystemSubView,
    pub focus_sub_view: FocusSubView,
    pub games_sub_view: GamesSubView,
    pub ai_sub_view: AiSubView,
    pub agent_status: AgentStatus,
    pub agent_input: String,
    pub agent_last_user: String,
    pub agent_last_reply: String,
    pub agent_pending_action: Option<AgentAction>,
    pub agent_reply_seq: u64,
    pub stt_listening: bool,
    pub pc_download: Option<DownloadBanner>,
    pub hourly_screen_secs: [u32; 24],
    pub hourly_screen_day: i32,
    pub scroll_notif: usize,
    pub scroll_ai: usize,
    pub scroll_screen: usize,
    pub dock_sub_view: DockSubView,
    pub screen_range: ScreenTimeRange,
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
    pub opencode_today: Option<OpenCodeTodayStats>,
    pub media_phase: f32,
    pub focus: FocusTimer,
    pub breathe: BreatheSession,
    pub vitals: SystemVitals,
    pub now_local: LocalDateTime,
    pub cal_view_year: i32,
    pub cal_view_month: u8,
    pub cal_selected_day: u8,
    pub store: KokoStore,
    pub privacy: PrivacySnapshot,
    pub volume: MasterVolumeSnapshot,
    pub volume_osd_until: Option<Instant>,
    pub audio_devices: Vec<AudioOutputDevice>,
    pub dev: DevSnapshot,
    pub update: UpdateState,
    pub manual_update_check: bool,
    pub active_hud: Option<(SystemHudEvent, Instant)>,
    pub mini_game: StarCatchGame,
    pub ttt_game: TicTacToeGame,
    pub reaction_game: ReactionGame,
    pub runner_game: CatRunnerGame,
    pub chess_game: ChessGame,
    pub snake_game: SnakeGame,
    pub g2048_game: Game2048,
    treat_idx: usize,
    prev_build: Option<String>,
    build_started_at: Option<Instant>,
    pending_audio_cue: Option<AudioCue>,
    pending_stop_sfx: bool,
    sfx_stop_at: Option<Instant>,
    last_meme_sfx_at: Option<Instant>,
    last_regular_sfx_at: Option<Instant>,
    last_any_sfx_at: Option<Instant>,
    recent_sfx: VecDeque<SituationalSfx>,
    sfx_cycle_cursor: usize,
    pub creator_mode: Option<CreatorKind>,
    pub creator_name: String,
    pub creator_shape: CustomSkinShape,
    pub creator_bg_idx: usize,
    pub creator_color_idx: usize,
    pub speech_bubble: Option<(String, Instant)>,
    pub active_alert: Option<(String, Instant)>,
    next_talk_at: Instant,
    last_alert_at: Option<Instant>,
    pub shelf_files: Vec<ShelfItem>,
    pub shelf_page: usize,
    pub recent_apps: Vec<AppShortcut>,
    pub todo_page: usize,
    pub active_input: Option<InputTarget>,
    pub todo_draft: String,
    pub cal_note_draft: String,
    pub weather_city_draft: String,
    pub name_draft: String,
    pub dev_repo_draft: String,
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
    prev_ac_online: Option<bool>,
    low_battery_warned: bool,
    last_hud_speech_at: Option<Instant>,
    last_stress_speech_at: Option<Instant>,
    last_media_title: String,
    rizz_line_count: u32,
    game_play_rounds: u32,
    game_active_secs: u32,
    pub in_game_mode: bool,
    pub active_game_name: Option<String>,
    last_overgame_roast_at: Option<Instant>,
}

impl AppState {
    /// Initializes application state and loads persisted store.
    pub fn new(log_enabled: bool, local_now: LocalDateTime) -> Self {
        let mut store = KokoStore::load();
        store.compact_screen_history(ymd_to_days(local_now.year, local_now.month, local_now.day));
        let focus = FocusTimer::new(store.focus_minutes);
        let weather_city_draft = store.weather_city.clone();
        let dev_repo_draft = store.watched_repo.clone();
        let weather_enabled = store.weather_enabled;
        let onboarding = store.user_name.is_none();
        let now = Instant::now();
        let sound_fx = store.sound_fx_enabled;
        let onboarding_music = if onboarding && sound_fx {
            Some(AudioCue::OnboardingMusic)
        } else {
            None
        };
        let clipboard_capture_enabled = store.clipboard_capture_enabled;
        let shelf_files: Vec<ShelfItem> = store
            .shelf_paths
            .iter()
            .map(|p| ShelfItem {
                name: std::path::Path::new(p)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("File")
                    .to_string(),
                path: p.clone(),
            })
            .collect();
        let recent_apps = if store.recent_capture_enabled {
            store.recent_apps.clone()
        } else {
            Vec::new()
        };
        let mut state = Self {
            mode: if onboarding {
                IslandMode::Expanded
            } else {
                IslandMode::Collapsed
            },
            active_tab: IslandTab::Home,
            sys_sub_view: SystemSubView::Stats,
            focus_sub_view: FocusSubView::Timer,
            games_sub_view: GamesSubView::StarCatch,
            ai_sub_view: AiSubView::AiUsage,
            agent_status: AgentStatus::NotInstalled,
            agent_input: String::new(),
            agent_last_user: String::new(),
            agent_last_reply: String::new(),
            agent_pending_action: None,
            agent_reply_seq: 0,
            stt_listening: false,
            pc_download: None,
            hourly_screen_secs: [0; 24],
            hourly_screen_day: 0,
            scroll_notif: 0,
            scroll_ai: 0,
            scroll_screen: 0,
            dock_sub_view: DockSubView::Apps,
            screen_range: ScreenTimeRange::Today,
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
            clipboard_capture_enabled,
            clipboard_items: crate::providers::clipboard::load_clip_history()
                .into_iter()
                .map(|p| ClipEntry {
                    text: p.text,
                    time_label: p.time_label,
                    kind: p.kind,
                    ts_secs: p.ts_secs,
                })
                .collect(),
            clip_page: 0,
            clip_copied_flash_until: None,
            running_ai_apps: HashSet::new(),
            codex_quota_pct: None,
            opencode_today: None,
            media_phase: 0.0,
            focus,
            breathe: BreatheSession::default(),
            vitals: SystemVitals::default(),
            now_local: local_now,
            cal_view_year: local_now.year,
            cal_view_month: local_now.month,
            cal_selected_day: local_now.day,
            store,
            privacy: PrivacySnapshot::default(),
            volume: MasterVolumeSnapshot::default(),
            volume_osd_until: None,
            audio_devices: Vec::new(),
            dev: DevSnapshot::default(),
            update: UpdateState::Idle,
            manual_update_check: false,
            active_hud: None,
            mini_game: StarCatchGame::default(),
            ttt_game: TicTacToeGame::default(),
            reaction_game: ReactionGame::default(),
            runner_game: CatRunnerGame::default(),
            chess_game: ChessGame::default(),
            snake_game: SnakeGame::default(),
            g2048_game: Game2048::default(),
            treat_idx: 0,
            prev_build: None,
            build_started_at: None,
            pending_audio_cue: onboarding_music.clone(),
            pending_stop_sfx: false,
            sfx_stop_at: onboarding_music.map(|_| now + MAX_AUDIO_DURATION),
            last_meme_sfx_at: None,
            last_regular_sfx_at: None,
            last_any_sfx_at: None,
            recent_sfx: VecDeque::with_capacity(6),
            sfx_cycle_cursor: 0,
            creator_mode: None,
            creator_name: String::new(),
            creator_shape: CustomSkinShape::CatEars,
            creator_bg_idx: 0,
            creator_color_idx: 0,
            speech_bubble: None,
            active_alert: None,
            next_talk_at: now + Duration::from_secs(28),
            last_alert_at: None,
            shelf_files,
            shelf_page: 0,
            recent_apps,
            todo_page: 0,
            active_input: None,
            todo_draft: String::new(),
            cal_note_draft: String::new(),
            weather_city_draft,
            name_draft: String::new(),
            dev_repo_draft,
            width: Spring::new(COLLAPSED_W_DIP, 420.0, 34.0),
            height: Spring::new(COLLAPSED_H_DIP, 420.0, 34.0),
            radius: Spring::new(COLLAPSED_RADIUS_DIP, 420.0, 34.0),
            hover_glow: Spring::new(0.0, 300.0, 28.0),
            logger: RingLogger::new(log_enabled),
            user_idle_ms: 0,
            malfunction_until: None,
            last_screen_tick: now,
            last_save_tick: now,
            last_tick: now,
            prev_ac_online: None,
            low_battery_warned: false,
            last_hud_speech_at: None,
            last_stress_speech_at: None,
            last_media_title: String::new(),
            rizz_line_count: 0,
            game_play_rounds: 0,
            game_active_secs: 0,
            in_game_mode: false,
            active_game_name: None,
            last_overgame_roast_at: None,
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

    /// Returns active speech bubble text if it hasn't expired yet.
    pub fn active_speech(&self) -> Option<&str> {
        self.speech_bubble
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(txt, _)| txt.as_str())
    }

    /// Returns true while the scroll-wheel volume OSD overlay is active.
    pub fn has_volume_osd(&self) -> bool {
        self.volume_osd_until
            .is_some_and(|until| Instant::now() < until)
    }

    /// Returns active high-usage / low-battery alert message if still fresh.
    pub fn active_alert_text(&self) -> Option<&str> {
        self.active_alert
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(txt, _)| txt.as_str())
    }

    /// Queues a low-volume situational SFX with tier cooldown and voice/audio conflict guards.
    pub fn trigger_situational_sfx(&mut self, sfx: SituationalSfx) -> bool {
        if !self.store.sound_fx_enabled
            || self.in_game_mode
            || self.is_onboarding()
            || self.media.is_playing
            || self.privacy.mic_active
            || (self.audio.peak >= 0.032 && sfx != SituationalSfx::Overgame)
            || self.sfx_stop_at.is_some()
            || self.pet.mood == Mood::Sleepy
            || self.pending_audio_cue.is_some()
        {
            return false;
        }
        let now = Instant::now();
        if self
            .last_any_sfx_at
            .is_some_and(|t| now.duration_since(t) < MIN_ANY_SFX_GAP)
        {
            return false;
        }
        let reg_cooldown = Duration::from_secs(self.store.interact_freq.regular_sfx_secs());
        let tier_ok = if sfx.is_regular() {
            self.last_regular_sfx_at
                .is_none_or(|t| now.duration_since(t) >= reg_cooldown)
        } else {
            self.last_meme_sfx_at
                .is_none_or(|t| now.duration_since(t) >= MEME_SFX_COOLDOWN)
        };
        if !tier_ok {
            return false;
        }
        if sfx.is_regular() {
            self.last_regular_sfx_at = Some(now);
        } else {
            self.last_meme_sfx_at = Some(now);
        }
        self.last_any_sfx_at = Some(now);
        if self.recent_sfx.len() >= 5 {
            self.recent_sfx.pop_front();
        }
        self.recent_sfx.push_back(sfx);
        self.pending_audio_cue = Some(AudioCue::Situational(sfx));
        self.sfx_stop_at = Some(now + MAX_AUDIO_DURATION);
        true
    }

    /// Picks the next eligible situational SFX from `pool`, avoiding recent back-to-back repeats.
    pub fn trigger_cycled_sfx(&mut self, pool: &[SituationalSfx]) -> bool {
        if pool.is_empty() {
            return false;
        }
        let now = Instant::now();
        let reg_cooldown = Duration::from_secs(self.store.interact_freq.regular_sfx_secs());
        let eligible: Vec<SituationalSfx> = pool
            .iter()
            .copied()
            .filter(|sfx| {
                if sfx.is_regular() {
                    self.last_regular_sfx_at
                        .is_none_or(|t| now.duration_since(t) >= reg_cooldown)
                } else {
                    self.last_meme_sfx_at
                        .is_none_or(|t| now.duration_since(t) >= MEME_SFX_COOLDOWN)
                }
            })
            .collect();

        if eligible.is_empty() {
            return false;
        }

        let fresh: Vec<SituationalSfx> = eligible
            .iter()
            .copied()
            .filter(|sfx| !self.recent_sfx.contains(sfx))
            .collect();
        let pick_list = if !fresh.is_empty() {
            fresh
        } else {
            let last = self.recent_sfx.back().copied();
            let non_last: Vec<SituationalSfx> = eligible
                .iter()
                .copied()
                .filter(|sfx| Some(*sfx) != last)
                .collect();
            if non_last.is_empty() {
                eligible
            } else {
                non_last
            }
        };

        let idx = self.sfx_cycle_cursor % pick_list.len();
        self.sfx_cycle_cursor = self.sfx_cycle_cursor.wrapping_add(1);
        let chosen = pick_list[idx];
        self.trigger_situational_sfx(chosen)
    }

    /// Active skin display name (custom skin if selected, else built-in preset).
    pub fn active_skin_label(&self) -> &str {
        if let Some(idx) = self.store.active_custom_skin {
            if let Some(sk) = self.store.custom_skins.get(idx) {
                return &sk.name;
            }
        }
        self.store.pet_skin.label()
    }

    /// Active theme display name (custom theme if selected, else built-in preset).
    pub fn active_theme_label(&self) -> &str {
        if let Some(idx) = self.store.active_custom_theme {
            if let Some(th) = self.store.custom_themes.get(idx) {
                return &th.name;
            }
        }
        self.store.theme_preset.label()
    }

    /// Displays a short speech bubble line for `secs` seconds and queues matching voice/SFX audio.
    pub fn say(&mut self, text: impl Into<String>, secs: u64) {
        if self.in_game_mode || !self.store.koko_talk_enabled {
            return;
        }
        let msg = text.into();
        if self.store.sound_fx_enabled {
            let lower = msg.to_ascii_lowercase();
            let external_voice_ongoing =
                self.media.is_playing || self.privacy.mic_active || self.audio.peak >= 0.032;
            if lower.contains("hus") && !self.privacy.mic_active {
                self.pending_audio_cue = Some(AudioCue::HusSfx);
                self.sfx_stop_at = Some(Instant::now() + MAX_AUDIO_DURATION);
            } else if self.store.voice_tts_enabled
                && self.pending_audio_cue.is_none()
                && self.sfx_stop_at.is_none()
                && !external_voice_ongoing
            {
                self.pending_audio_cue = Some(AudioCue::Speak(msg.clone()));
            }
        }
        self.speech_bubble = Some((msg, Instant::now() + Duration::from_secs(secs)));
        self.sync_targets();
        self.reset_clock();
    }

    fn maybe_say_event(&mut self, msg: impl Into<String>, secs: u64) {
        if self.store.koko_talk_enabled
            && !self.is_onboarding()
            && self.store.interact_freq != InteractionFreq::Off
            && self.active_speech().is_none()
        {
            self.say(msg, secs);
        }
    }

    /// Generates and displays a fresh, non-repeating contextual Gen-Z line based on live state.
    pub fn say_contextual(&mut self, secs: u64) {
        let (weather_cond, weather_temp_c) = match &self.weather {
            WeatherState::Ready(w) => (Some(w.condition.as_str()), Some(w.temp_c)),
            _ => (None, None),
        };
        let hud_summary = self
            .active_hud
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(ev, _)| ev.title.as_str());
        let todo_pending = self.store.todos.iter().filter(|t| !t.done).count();
        let unread_notifs = self.notifications.items.len();
        let ctx = SpeechContext {
            user_name: self.store.user_name.as_deref(),
            idle_secs: self.user_idle_ms / 1000,
            hour: self.now_local.hour,
            media_playing: self.media.is_playing,
            media_title: if self.media.title.is_empty() {
                None
            } else {
                Some(self.media.title.as_str())
            },
            cpu_pct: self.metrics.cpu_pct,
            ram_pct: self.metrics.ram_pct,
            battery_pct: self.metrics.battery_pct,
            ac_online: self.metrics.ac_online,
            pet_energy: self.store.pet_energy,
            ai_active: self.running_ai_apps.iter().next().map(|s| s.as_str()),
            is_building: self.dev.active_build.is_some(),
            git_dirty: self.dev.git.as_ref().map(|g| g.dirty_count).unwrap_or(0),
            weather_cond,
            weather_temp_c,
            privacy_live: self.privacy.mic_active || self.privacy.cam_active,
            hud_summary,
            focus_running: self.focus.running,
            todo_pending,
            unread_notifs,
            chess_in_check: self.active_tab == IslandTab::Games
                && self.games_sub_view == GamesSubView::Chess
                && self.chess_game.in_check,
        };
        let (line, is_rizz) = self.pet.pick_contextual_line(&ctx);
        if is_rizz {
            self.pet.on_pet();
            self.rizz_line_count = self.rizz_line_count.wrapping_add(1);
            // Play the rizz track only sometimes (every other rizz line + 10-minute cooldown).
            if self.rizz_line_count % 2 == 1 {
                let _ = self.trigger_situational_sfx(SituationalSfx::Rizz);
            }
        }
        self.say(line, secs);
    }

    /// Drains any pending audio cue (`HusSfx`, `OnboardingMusic`, or `Speak`) for playback.
    pub fn take_audio_cue(&mut self) -> Option<AudioCue> {
        self.pending_audio_cue.take()
    }

    /// Returns true once when active `PlaySoundW` SFX/music should be stopped immediately.
    pub fn take_stop_sfx(&mut self) -> bool {
        let stop = self.pending_stop_sfx;
        self.pending_stop_sfx = false;
        stop
    }

    /// Feeds Koko a treat (Coffee / Ramen / Matcha), boosting energy and happiness.
    pub fn feed_koko(&mut self) {
        const TREATS: [(&str, &str); 3] = [
            ("Coffee", "iced coffee hitting frfr, locked in"),
            ("Ramen", "ramen is bussin af, big vibe"),
            ("Matcha", "matcha energy W, zero cap"),
        ];
        let (_, msg) = TREATS[self.treat_idx % TREATS.len()];
        self.treat_idx = self.treat_idx.wrapping_add(1);
        self.store.pet_energy = self.store.pet_energy.saturating_add(25).min(100);
        self.store.save();
        self.pet.on_pet();
        self.trigger_situational_sfx(SituationalSfx::SaxChill);
        self.say(msg, 4);
    }

    /// Wall-clock active AI seconds for today without double-counting concurrent AI apps.
    pub fn today_ai_wall_secs(&self) -> u32 {
        let today = self.now_local.date_key();
        let persisted_wall = if self.store.ai_wall_date == today {
            self.store.ai_wall_secs
        } else {
            0
        };
        let max_stored = self
            .store
            .screen_daily
            .iter()
            .filter(|e| e.date == today && e.is_ai)
            .map(|e| e.secs)
            .max()
            .unwrap_or(0);
        let oc_secs = self.opencode_today.map_or(0, |s| s.active_secs);
        persisted_wall.max(max_stored).max(oc_secs)
    }

    /// Returns `(ai_streak_days, today_ai_mins, budget_pct)` for the AI & Session Pace summary.
    pub fn ai_pace_summary(&self) -> (u32, u32, u8) {
        let wall_secs = self.today_ai_wall_secs();
        let mins = wall_secs / 60;
        let budget_secs = (self.store.ai_budget_minutes.max(30) * 60) as u64;
        let pct = pct_of_budget(wall_secs, budget_secs, wall_secs >= 15);
        (self.store.ai_streak_days, mins, pct)
    }

    /// Returns true if the island should stay open when clicking outside (e.g., dragging files to Shelf or mandatory update).
    pub fn keeps_open_on_outside_click(&self) -> bool {
        self.is_update_required()
            || (self.active_tab == IslandTab::Dock && self.dock_sub_view == DockSubView::Shelf)
    }

    /// Returns true when a newer GitHub release is available and blocks normal use until updated.
    pub fn is_update_required(&self) -> bool {
        self.update.is_blocking()
    }

    /// Applies an updater state snapshot; returns true when the new binary is ready for restart.
    pub fn set_update_state(&mut self, next: UpdateState) -> bool {
        let ready = matches!(next, UpdateState::ReadyToRestart);
        let was_blocking = self.is_update_required();
        let manual = self.manual_update_check;
        if !matches!(next, UpdateState::Checking) {
            self.manual_update_check = false;
        }
        self.update = next;
        if self.is_update_required() {
            self.is_visible = true;
            self.mode = IslandMode::Expanded;
            self.active_input = None;
            self.sync_targets();
            if !was_blocking {
                self.say("new update dropped! click Update to continue", 5);
            }
        } else if manual {
            match &self.update {
                UpdateState::UpToDate => {
                    self.say(
                        format!("Up to date! (v{LOCAL_VERSION}.{})", local_build_rev()),
                        3,
                    );
                }
                UpdateState::Idle => {
                    self.say("could not reach GitHub releases rn", 3);
                }
                _ => {}
            }
        }
        self.sync_contextual_mood();
        self.reset_clock();
        ready
    }

    /// Returns true when waiting for the user's name on first launch.
    pub fn is_onboarding(&self) -> bool {
        self.store.user_name.is_none()
    }

    /// Returns active system hardware/setting HUD banner if not yet expired.
    pub fn active_hud_event(&self) -> Option<&SystemHudEvent> {
        self.active_hud
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(ev, _)| ev)
    }

    /// Surfaces a transient Wi-Fi, Bluetooth, Volume, Power, or Caps Lock HUD event on the island.
    pub fn set_hud_event(&mut self, ev: SystemHudEvent) {
        let now = Instant::now();
        if ev.kind == HudKind::Volume {
            if let Some(pct) = ev.level_pct {
                self.volume.percent = pct;
                self.volume.muted = !ev.active;
            }
        }
        let msg = match ev.kind {
            HudKind::Wifi if !ev.active => Some(("wi-fi dropped! offline arc", false)),
            HudKind::Wifi => Some(("wi-fi connected, back online!", true)),
            HudKind::Bluetooth if !ev.active => Some(("bluetooth disconnected", false)),
            HudKind::Bluetooth => Some(("bluetooth paired & vibing", true)),
            HudKind::Power if ev.active => Some(("charger plugged in, full juice!", true)),
            HudKind::Power => Some(("unplugged! running on battery rn", false)),
            HudKind::CapsLock if ev.active => Some(("CAPS LOCK ON!! who we yelling at", true)),
            HudKind::Volume if !ev.active || ev.level_pct == Some(0) => {
                Some(("muted audio fr", false))
            }
            _ => None,
        };
        if let Some((_, happy)) = msg {
            if happy {
                self.pet.on_pet();
            } else {
                self.pet.express_mood(Mood::Sad);
            }
        }
        let hud_cd_ok = self
            .last_hud_speech_at
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(12));
        if hud_cd_ok {
            if let Some((line, _)) = msg {
                self.last_hud_speech_at = Some(now);
                self.maybe_say_event(line, 3);
            }
        }
        self.active_hud = Some((ev, now + Duration::from_secs(3)));
        self.sync_targets();
        self.sync_contextual_mood();
        self.reset_clock();
    }

    /// Returns true if the island is currently collapsed into the ultra-thin top bar.
    pub fn is_thin_resting(&self) -> bool {
        self.mode == IslandMode::Collapsed
            && self.store.collapsed_style == CollapsedStyle::ThinBar
            && !self.thin_peek_active
            && !self.has_active_notif_toast()
            && self.active_hud_event().is_none()
            && self.active_download_banner().is_none()
            && self.active_speech().is_none()
            && self.active_alert_text().is_none()
            && !self.has_volume_osd()
            && !self.privacy.mic_active
            && !self.privacy.cam_active
    }

    /// Returns true if the collapsed pill currently displays text/stats beside Koko's eyes.
    pub fn has_collapsed_content(&self) -> bool {
        if self.is_thin_resting() {
            return false;
        }
        if self.mode == IslandMode::Collapsed
            && self.store.collapsed_style == CollapsedStyle::EyesOnly
            && !self.has_active_notif_toast()
            && self.active_hud_event().is_none()
            && self.active_download_banner().is_none()
            && self.active_speech().is_none()
            && self.active_alert_text().is_none()
            && !self.has_volume_osd()
            && self.active_alert_text().is_none()
        {
            return false;
        }
        self.has_active_notif_toast()
            || self.active_hud_event().is_some()
            || self.active_download_banner().is_some()
            || self.has_volume_osd()
            || self.active_speech().is_some()
            || self.active_alert_text().is_some()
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
                    && (self.active_tab == IslandTab::Home
                        || (self.active_tab == IslandTab::System
                            && self.sys_sub_view == SystemSubView::Stats))))
    }

    /// Returns true when the Core Audio peak meter should sample system audio.
    pub fn wants_audio_metering(&self) -> bool {
        self.is_visible && self.store.ambient_light_enabled
    }

    /// Returns true when the compact top-right game telemetry overlay should be shown.
    pub fn game_overlay_active(&self) -> bool {
        self.in_game_mode && self.store.game_overlay_enabled
    }

    /// Approximate frame time latency in milliseconds from the latest FPS sample.
    pub fn frame_latency_ms(&self) -> f32 {
        let fps = self.metrics.fps.max(self.metrics.refresh_hz).max(1);
        1000.0 / (fps as f32)
    }

    /// Computes primary and secondary reactive ambient light colors plus intensity `0..1`.
    pub fn ambient_light(&self) -> Option<((f32, f32, f32), (f32, f32, f32), f32)> {
        if !self.store.ambient_light_enabled || self.store.ambient_style == AmbientStyle::Off {
            return None;
        }
        let intensity = (0.16 + self.ambient_energy * 0.84).clamp(0.16, 1.0);
        let (c1, c2) = match self.store.ambient_style {
            AmbientStyle::Off => return None,
            AmbientStyle::Reactive => {
                let stereo_shift = 44.0 + (self.audio.right - self.audio.left).abs() * 70.0;
                (
                    hsl_to_rgb(self.ambient_hue, 0.86, 0.58),
                    hsl_to_rgb((self.ambient_hue + stereo_shift) % 360.0, 0.88, 0.60),
                )
            }
            AmbientStyle::Rainbow => {
                let h = (self.ambient_hue * 2.2) % 360.0;
                (hsl_to_rgb(h, 0.94, 0.58), hsl_to_rgb((h + 120.0) % 360.0, 0.94, 0.60))
            }
            AmbientStyle::NeonCyan => ((0.14, 0.88, 1.0), (0.34, 0.52, 1.0)),
            AmbientStyle::Sunset => ((1.0, 0.44, 0.24), (0.98, 0.26, 0.56)),
            AmbientStyle::Emerald => ((0.10, 0.92, 0.56), (0.20, 0.78, 0.92)),
            AmbientStyle::Violet => ((0.64, 0.30, 1.0), (0.96, 0.32, 0.76)),
            AmbientStyle::Ice => ((0.76, 0.92, 1.0), (0.48, 0.72, 0.98)),
        };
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

    /// Total screen time seconds in the immediately preceding comparison window.
    pub fn screen_time_prev_total(&self, range: ScreenTimeRange) -> u32 {
        let today = ymd_to_days(self.now_local.year, self.now_local.month, self.now_local.day);
        self.store
            .screen_daily
            .iter()
            .filter_map(|e| {
                let d = parse_ymd_days(&e.date)?;
                let diff = today - d;
                let include = match range {
                    ScreenTimeRange::Today => diff == 1,
                    ScreenTimeRange::Week => (7..14).contains(&diff),
                    ScreenTimeRange::Month => (30..60).contains(&diff),
                    ScreenTimeRange::Overall => false,
                };
                include.then_some(e.secs)
            })
            .sum()
    }

    /// Last 7 days of `(day_initial, total_secs)` ordered oldest -> today for the weekly bar chart.
    pub fn screen_time_weekly_bars(&self) -> Vec<(char, u32)> {
        let today = ymd_to_days(self.now_local.year, self.now_local.month, self.now_local.day);
        const DAYS: [char; 7] = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];
        let mut out = Vec::with_capacity(7);
        for offset in (0..7).rev() {
            let day = today - offset;
            let wd = ((day + 3).rem_euclid(7)) as usize;
            let secs: u32 = self
                .store
                .screen_daily
                .iter()
                .filter(|e| parse_ymd_days(&e.date) == Some(day))
                .map(|e| e.secs)
                .sum();
            out.push((DAYS[wd], secs));
        }
        out
    }

    /// Aggregates screen time rows across `Today`, `Week` (7d), `Month` (30d), or `Overall`.
    pub fn screen_time_rows(&self, range: ScreenTimeRange) -> Vec<ScreenTimeEntry> {
        let today_days = ymd_to_days(self.now_local.year, self.now_local.month, self.now_local.day);
        let mut totals: Vec<ScreenTimeEntry> = Vec::new();

        let add_into = |acc: &mut Vec<ScreenTimeEntry>, name: &str, secs: u32, is_ai: bool| {
            if let Some(existing) = acc.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
                existing.secs = existing.secs.saturating_add(secs);
                existing.is_ai |= is_ai;
            } else {
                acc.push(ScreenTimeEntry {
                    name: name.to_string(),
                    secs,
                    is_ai,
                });
            }
        };

        for entry in &self.store.screen_daily {
            let include = match range {
                ScreenTimeRange::Overall => true,
                ScreenTimeRange::Today => {
                    parse_ymd_days(&entry.date).is_some_and(|d| d == today_days)
                }
                ScreenTimeRange::Week => {
                    parse_ymd_days(&entry.date).is_some_and(|d| {
                        let diff = today_days - d;
                        (0..7).contains(&diff)
                    })
                }
                ScreenTimeRange::Month => {
                    parse_ymd_days(&entry.date).is_some_and(|d| {
                        let diff = today_days - d;
                        (0..30).contains(&diff)
                    })
                }
            };
            if include {
                add_into(&mut totals, &entry.name, entry.secs, entry.is_ai);
            }
        }

        if range == ScreenTimeRange::Overall {
            for old in &self.store.screen_older {
                add_into(&mut totals, &old.name, old.secs, old.is_ai);
            }
        }

        totals.sort_by_key(|a| std::cmp::Reverse(a.secs));
        totals
    }

    /// Builds AI model app rows (`Antigravity`, `Codex`, `OpenCode`, plus any detected AI apps).
    pub fn ai_usage_rows(&self) -> Vec<AiUsageRow> {
        let budget_secs = (self.store.ai_budget_minutes.max(30) * 60) as u64;
        let today_rows = self.screen_time_rows(ScreenTimeRange::Today);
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
        for entry in &today_rows {
            if entry.is_ai && !names.iter().any(|n| n.eq_ignore_ascii_case(&entry.name)) {
                names.push(entry.name.clone());
            }
        }

        let mut rows: Vec<AiUsageRow> = names
            .into_iter()
            .map(|name| {
                let is_live = self.running_ai_apps.iter().any(|n| n.eq_ignore_ascii_case(&name));
                let tracked_secs = today_rows
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&name))
                    .map(|s| s.secs)
                    .unwrap_or(0);
                let (secs, detail) = if name.eq_ignore_ascii_case("OpenCode") {
                    if let Some(oc) = self.opencode_today {
                        let d = if oc.assistant_turns > 0 || oc.total_tokens > 0 {
                            Some(format!(
                                "{}t \u{2022} {} tok",
                                oc.assistant_turns,
                                format_tokens_short(oc.total_tokens)
                            ))
                        } else {
                            None
                        };
                        (tracked_secs.max(oc.active_secs), d)
                    } else {
                        (tracked_secs, None)
                    }
                } else {
                    (tracked_secs, None)
                };

                let (used_pct, is_quota) =
                    if name.eq_ignore_ascii_case("Codex") && self.codex_quota_pct.is_some() {
                        (self.codex_quota_pct.unwrap_or(0), true)
                    } else {
                        (
                            pct_of_budget(secs, budget_secs, (is_live && secs > 0) || secs >= 15),
                            false,
                        )
                    };

                AiUsageRow {
                    name,
                    is_live,
                    secs,
                    used_pct,
                    is_quota,
                    detail,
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
        if let Some((_, until)) = &self.speech_bubble {
            if now >= *until {
                self.speech_bubble = None;
                self.sync_targets();
            }
        }
        if let Some(until) = self.volume_osd_until {
            if now >= until {
                self.volume_osd_until = None;
                self.sync_targets();
            }
        }
        if let Some(stop_at) = self.sfx_stop_at {
            if now >= stop_at {
                self.sfx_stop_at = None;
                self.pending_stop_sfx = true;
            }
        }
        if let Some((_, until)) = &self.active_alert {
            if now >= *until {
                self.active_alert = None;
                self.sync_targets();
            }
        }
        if let Some((_, until)) = &self.active_hud {
            if now >= *until {
                self.active_hud = None;
                self.sync_targets();
            }
        }

        self.reaction_game.step(now);
        if let Some(ttt_result) = self.ttt_game.step(now) {
            if !self.record_game_round(None) {
                match ttt_result {
                    Some(true) => {
                        self.pet.express_mood(Mood::Sad);
                        self.trigger_cycled_sfx(&[
                            SituationalSfx::Win,
                            SituationalSfx::Hype,
                            SituationalSfx::Boom,
                        ]);
                        self.say("ok ok you cooked me in Tic-Tac-Toe", 4);
                    }
                    Some(false) => {
                        self.pet.on_pet();
                        self.trigger_cycled_sfx(&[
                            SituationalSfx::SadAwe,
                            SituationalSfx::Faaah,
                            SituationalSfx::ErrorBonk,
                        ]);
                        self.say("gg ez, Koko owns the board", 4);
                    }
                    None => self.say("stalemate fr, run it back", 4),
                }
            }
        }

        if let Some(chess_res) = self.chess_game.step(now) {
            if !self.record_game_round(Some("Chess")) {
                self.on_chess_outcome(chess_res);
            }
        }

        if let Some(summary) = self.runner_game.step(dt) {
            let roasted = self.record_game_round(Some("Koko Run"));
            let new_best = summary.score > self.store.runner_best;
            if new_best {
                self.store.runner_best = summary.score;
            }
            let today = self.now_local.date_key();
            self.store.record_leaderboard("Koko Run", summary.score, &today);
            self.store.pet_energy = self.store.pet_energy.saturating_add(6).min(100);
            self.store.save();
            if !roasted {
                if new_best && summary.score >= 40 {
                    self.pet.on_pet();
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::Win,
                        SituationalSfx::Hype,
                        SituationalSfx::Boom,
                    ]);
                    self.say(
                        format!(
                            "NEW PR! Koko ran {} pts ({} treats)!",
                            summary.score, summary.treats
                        ),
                        4,
                    );
                } else {
                    self.pet.express_mood(Mood::Sad);
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::ErrorBonk,
                        SituationalSfx::Faaah,
                        SituationalSfx::SadAwe,
                    ]);
                    self.say(
                        format!("bonked at {}! (best {})", summary.score, self.store.runner_best),
                        4,
                    );
                }
            }
        }

        if let Some(finished_score) = self.mini_game.step(dt) {
            let roasted = self.record_game_round(Some("Star Catch"));
            let new_best = finished_score > self.store.game_best;
            if new_best {
                self.store.game_best = finished_score;
            }
            let today = self.now_local.date_key();
            self.store.record_leaderboard("Star Catch", finished_score, &today);
            self.store.pet_energy = self.store.pet_energy.saturating_add(10).min(100);
            self.store.save();
            if !roasted {
                self.pet.on_pet();
                if new_best && finished_score >= 5 {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::Win,
                        SituationalSfx::Hype,
                        SituationalSfx::SaxChill,
                    ]);
                } else if finished_score >= 8 {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::Hype,
                        SituationalSfx::Win,
                        SituationalSfx::MysterySpy,
                    ]);
                } else if finished_score < 4 {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::SadAwe,
                        SituationalSfx::Faaah,
                        SituationalSfx::ErrorBonk,
                    ]);
                }
                self.say(
                    format!("clutch! scored {finished_score} (best {})", self.store.game_best),
                    4,
                );
            }
        }

        if let Some(snake_end) = self.snake_game.step(dt) {
            self.on_snake_finished(snake_end);
        }

        if self.mode == IslandMode::Expanded && self.active_tab == IslandTab::Games && !self.is_hovered {
            if self.games_sub_view == GamesSubView::Snake && self.snake_game.active {
                let (nx, ny) = self.snake_game.head_norm_xy();
                self.pet.look_toward(nx, ny);
            } else if self.games_sub_view == GamesSubView::Game2048 && self.g2048_game.score > 0 {
                let (nx, ny) = self.g2048_game.focus_norm_xy();
                self.pet.look_toward(nx, ny);
            }
        }

        let mut action = UiAction::None;
        if self.focus.check_completed() {
            self.record_focus_completion();
            self.pet.on_pet();
            self.trigger_cycled_sfx(&[
                SituationalSfx::Win,
                SituationalSfx::Hype,
                SituationalSfx::SaxChill,
            ]);
            self.say("understood the assignment, W focus", 4);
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
                || self.mini_game.active
                || self.runner_game.active
                || self.snake_game.active
                || self.has_active_notif_toast()
                || self.active_hud_event().is_some()
                || self.ttt_game.koko_think_at.is_some()
                || self.chess_game.koko_think_at.is_some()
                || matches!(self.reaction_game.phase, ReactionPhase::Waiting(_))
                || self.active_speech().is_some()
                || self.has_volume_osd()
                || self.active_alert_text().is_some()
                || self.thin_leave_at.is_some()
                || self.sfx_stop_at.is_some()
                || (self.store.ambient_light_enabled && self.ambient_energy > 0.01)
                || !self.width.is_settled()
                || !self.height.is_settled()
                || !self.radius.is_settled()
                || !self.hover_glow.is_settled()
                || self.pet.is_animating())
    }

    /// Applies a new SMTC media snapshot and updates spring targets, Roblox eyes, and mood.
    pub fn set_media(&mut self, next: MediaSnapshot) {
        if self.media == next {
            return;
        }
        let changed_track = next.is_playing
            && !next.title.is_empty()
            && next.title != self.last_media_title;
        if next.title.is_empty() {
            self.last_media_title.clear();
        } else if changed_track {
            self.last_media_title = next.title.clone();
        }
        self.media = next;
        self.pet.roblox_eyes = is_huss_media(&self.media);
        if changed_track {
            match classify_song_sentiment(&self.media.title, &self.media.artist, &self.lyrics) {
                SongSentiment::Happy | SongSentiment::Energetic => self.pet.on_pet(),
                SongSentiment::Sad => self.pet.express_mood(Mood::Sad),
                SongSentiment::Neutral => {}
            }
        }
        self.sync_targets();
        self.sync_contextual_mood();
        self.reset_clock();
    }

    /// Reloads persisted settings from disk after the standalone Settings window saves changes.
    pub fn reload_store_from_disk(&mut self) {
        let fresh = KokoStore::load();
        self.store = fresh;
        self.sync_targets();
        self.sync_contextual_mood();
    }

    /// Always speaks an explicit AI/voice reply via TTS when Voice TTS is enabled
    /// (regardless of expanded/collapsed mode or recent mic/media state).
    pub fn speak_reply(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() || !self.store.voice_tts_enabled {
            return;
        }
        self.pending_audio_cue = Some(AudioCue::Speak(trimmed.to_string()));
        self.reset_clock();
    }

    /// Applies a snapshot update from the standalone Qwen3-0.6B background worker.
    pub fn apply_agent_snapshot(&mut self, snap: AgentSnapshot) -> UiAction {
        let dl_toggled = matches!(self.agent_status, AgentStatus::Downloading { .. })
            != matches!(snap.status, AgentStatus::Downloading { .. });
        self.agent_status = snap.status;
        if dl_toggled {
            self.sync_targets();
        }
        if snap.reply_seq != self.agent_reply_seq {
            self.agent_reply_seq = snap.reply_seq;
            self.agent_last_reply = snap.last_reply;
            if let Some(action) = snap.completed_action {
                let ui_act = self.handle_agent_action(action);
                let msg = self.agent_last_reply.clone();
                if self.mode == IslandMode::Collapsed {
                    self.say(&msg, 3);
                }
                // Always speak AI agent replies back via TTS (expanded or collapsed).
                self.speak_reply(&msg);
                return ui_act;
            } else if !self.agent_last_reply.is_empty() {
                let msg = self.agent_last_reply.clone();
                if self.mode == IslandMode::Collapsed {
                    self.say(&msg, 3);
                }
                // Always speak AI agent replies back via TTS (expanded or collapsed).
                self.speak_reply(&msg);
            }
        }
        UiAction::None
    }

    fn submit_agent_prompt(&mut self) -> UiAction {
        let prompt = self.agent_input.trim().to_string();
        if prompt.is_empty() {
            return UiAction::None;
        }
        self.agent_input.clear();
        self.agent_last_user = prompt.clone();
        self.agent_pending_action = None;
        self.agent_last_reply = "Thinking...".to_string();
        UiAction::AgentAsk(prompt)
    }

    fn handle_agent_action(&mut self, action: AgentAction) -> UiAction {
        if action.is_risky() {
            self.agent_last_reply = format!("hold up, {}", action.summary());
            self.agent_pending_action = Some(action);
            return UiAction::None;
        }
        self.agent_last_reply = action.summary();
        match action {
            AgentAction::VolumeSet(p) => UiAction::AgentSetVolume(p),
            AgentAction::VolumeMute(m) => UiAction::AgentSetMute(m),
            AgentAction::MediaToggle => UiAction::Media(MediaCommand::TogglePlayPause),
            AgentAction::MediaNext => UiAction::Media(MediaCommand::NextTrack),
            AgentAction::MediaPrev => UiAction::Media(MediaCommand::PrevTrack),
            AgentAction::FocusStart(mins) => {
                self.focus.start_minutes(mins);
                self.say(&format!("focus timer set for {mins}m!"), 3);
                UiAction::None
            }
            AgentAction::TodoAdd(text) => {
                self.add_todo(text);
                self.say("added to todo!", 2);
                UiAction::None
            }
            AgentAction::OpenApp(target) => {
                if let Some(cmd) = resolve_allowed_app(&target) {
                    UiAction::LaunchApp(cmd.to_string())
                } else if let Some((display_name, path)) =
                    crate::search_popup::find_best_app(&target)
                {
                    self.agent_last_reply = format!("gotchu, opening {display_name} rn");
                    UiAction::LaunchApp(path)
                } else {
                    self.agent_last_reply = format!("couldn't find '{target}' on your pc rn");
                    UiAction::None
                }
            }
            AgentAction::OpenUrl(url) => UiAction::OpenUrl(url),
            AgentAction::RunCmd(_) => UiAction::None,
        }
    }

    /// Returns the highest-priority active download (Qwen3, Koko update, or browser download).
    pub fn active_download_banner(&self) -> Option<DownloadBanner> {
        if let AgentStatus::Downloading { pct, label } = &self.agent_status {
            return Some(DownloadBanner {
                label: label.clone(),
                pct: Some(*pct),
                bytes_done: 0,
            });
        }
        if let UpdateState::Downloading { bytes_done, .. } = &self.update {
            return Some(DownloadBanner {
                label: "Updating Koko".to_string(),
                pct: None,
                bytes_done: *bytes_done as u64,
            });
        }
        self.pc_download.clone()
    }

    /// Updates the detected PC browser download and refreshes collapsed pill targets when changed.
    pub fn set_pc_download(&mut self, next: Option<DownloadBanner>) {
        if self.pc_download != next {
            self.pc_download = next;
            self.sync_targets();
        }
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

    /// Updates real-time telemetry metrics snapshot and checks alert thresholds.
    pub fn set_metrics(&mut self, next: MetricsSnapshot) {
        let now = Instant::now();
        let prev_ac = self.prev_ac_online;
        self.prev_ac_online = next.ac_online;
        if prev_ac == Some(false) && next.ac_online == Some(true) {
            self.low_battery_warned = false;
            self.pet.on_pet();
            self.maybe_say_event("charger plugged in, energy restored!", 3);
        } else if next.ac_online == Some(false)
            && next.battery_pct.is_some_and(|b| b <= 20)
            && !self.low_battery_warned
        {
            self.low_battery_warned = true;
            self.pet.express_mood(Mood::Sleepy);
            let b = next.battery_pct.unwrap_or(0);
            self.maybe_say_event(format!("battery at {b}%! plug in soon fam"), 4);
        } else if next.battery_pct.is_some_and(|b| b > 25) || next.ac_online == Some(true) {
            self.low_battery_warned = false;
        }

        self.metrics = next;
        self.sync_contextual_mood();
        if !self.store.alerts_enabled {
            return;
        }
        let cooldown_ok = self
            .last_alert_at
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(45));
        if !cooldown_ok {
            return;
        }
        let alert = if next.cpu_pct >= 92 {
            Some(format!("High CPU {}%", next.cpu_pct))
        } else if next.ram_pct >= 92 {
            Some(format!("High RAM {}%", next.ram_pct))
        } else if next.battery_pct.is_some_and(|b| b <= 15) && next.ac_online == Some(false) {
            Some(format!("Low Battery {}%", next.battery_pct.unwrap_or(0)))
        } else {
            None
        };
        if let Some(msg) = alert {
            self.last_alert_at = Some(now);
            self.active_alert = Some((msg.clone(), now + Duration::from_secs(5)));
            if next.cpu_pct >= 92 || next.ram_pct >= 92 {
                let stress_ok = self
                    .last_stress_speech_at
                    .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60));
                if stress_ok {
                    self.last_stress_speech_at = Some(now);
                    self.maybe_say_event(format!("{msg}, pc sweating rn!"), 4);
                }
            }
            let played_meme = if next.cpu_pct >= 88 && next.ram_pct >= 85 {
                self.trigger_cycled_sfx(&[
                    SituationalSfx::Overload,
                    SituationalSfx::Boom,
                    SituationalSfx::Hype,
                ])
            } else {
                self.trigger_cycled_sfx(&[
                    SituationalSfx::Boom,
                    SituationalSfx::Overload,
                    SituationalSfx::MysterySpy,
                ])
            };
            if !played_meme {
                self.trigger_cycled_sfx(&[
                    SituationalSfx::Faaah,
                    SituationalSfx::ErrorBonk,
                    SituationalSfx::MysterySpy,
                ]);
            }
            self.sync_targets();
            self.reset_clock();
        }
    }

    /// Adjusts master system volume via mouse wheel over the island.
    /// Handles mouse-wheel scroll: scrolls active lists when expanded, else adjusts system volume.
    pub fn on_mouse_wheel(&mut self, delta_steps: i32) {
        if delta_steps == 0 {
            return;
        }
        if self.mode == IslandMode::Expanded {
            match (self.active_tab, self.sys_sub_view, self.focus_sub_view, self.ai_sub_view, self.dock_sub_view) {
                (IslandTab::System, SystemSubView::Notif, _, _, _) => {
                    let max_off = self.notifications.items.len().saturating_sub(4);
                    self.scroll_notif = if delta_steps < 0 {
                        (self.scroll_notif + 1).min(max_off)
                    } else {
                        self.scroll_notif.saturating_sub(1)
                    };
                    self.reset_clock();
                    return;
                }
                (IslandTab::Ai, _, _, AiSubView::AiUsage, _) => {
                    let max_off = self.ai_usage_rows().len().saturating_sub(4);
                    self.scroll_ai = if delta_steps < 0 {
                        (self.scroll_ai + 1).min(max_off)
                    } else {
                        self.scroll_ai.saturating_sub(1)
                    };
                    self.reset_clock();
                    return;
                }
                (IslandTab::Ai, _, _, AiSubView::ScreenTime, _) => {
                    let max_off = self.screen_time_rows(self.screen_range).len().saturating_sub(4);
                    self.scroll_screen = if delta_steps < 0 {
                        (self.scroll_screen + 1).min(max_off)
                    } else {
                        self.scroll_screen.saturating_sub(1)
                    };
                    self.reset_clock();
                    return;
                }
                (IslandTab::Focus, _, FocusSubView::Todo, _, _) => {
                    let max_p = self.todo_total_pages().saturating_sub(1);
                    self.todo_page = if delta_steps < 0 {
                        (self.todo_page + 1).min(max_p)
                    } else {
                        self.todo_page.saturating_sub(1)
                    };
                    self.reset_clock();
                    return;
                }
                (IslandTab::Dock, _, _, _, DockSubView::Clip) => {
                    let max_p = self.clip_total_pages().saturating_sub(1);
                    self.clip_page = if delta_steps < 0 {
                        (self.clip_page + 1).min(max_p)
                    } else {
                        self.clip_page.saturating_sub(1)
                    };
                    self.reset_clock();
                    return;
                }
                _ => {}
            }
        }
        if let Some(snap) = adjust_system_volume(delta_steps) {
            self.volume = snap;
            self.volume_osd_until = Some(Instant::now() + Duration::from_secs(2));
            self.sync_targets();
            self.reset_clock();
        }
    }

    /// Handles files dropped onto Koko (`WM_DROPFILES`), adding them to the in-memory File Shelf.
    pub fn on_files_dropped(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        let mut set_repo_msg: Option<String> = None;
        for path in paths.into_iter().rev() {
            if path.is_empty() {
                continue;
            }
            let p = std::path::Path::new(&path);
            if p.is_dir() && p.join(".git").exists() {
                self.store.watched_repo = path.clone();
                self.dev_repo_draft = path.clone();
                self.store.save();
                set_repo_msg = Some("watching dropped git repo, W".to_string());
            }
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string();
            self.shelf_files
                .retain(|item| !item.path.eq_ignore_ascii_case(&path));
            self.shelf_files.insert(0, ShelfItem { name, path });
        }
        if self.shelf_files.len() > 16 {
            self.shelf_files.truncate(16);
        }
        self.sync_shelf_to_store();
        self.shelf_page = 0;
        self.active_tab = IslandTab::Dock;
        self.dock_sub_view = DockSubView::Shelf;
        self.set_mode(IslandMode::Expanded);
        self.pet.on_pet();
        let msg = set_repo_msg.unwrap_or_else(|| {
            if count == 1 {
                "pinned file to shelf, W".to_string()
            } else {
                format!("pinned {count} files to shelf, valid")
            }
        });
        self.say(msg, 4);
    }

    fn sync_shelf_to_store(&mut self) {
        self.store.shelf_paths = self.shelf_files.iter().map(|s| s.path.clone()).collect();
        self.store.save();
    }

    /// Returns total pagination pages for the File Shelf tab.
    pub fn shelf_total_pages(&self) -> usize {
        self.shelf_files.len().div_ceil(4).max(1)
    }

    /// Updates real-time system audio peak levels for reactive ambient light.
    pub fn set_audio_level(&mut self, next: AudioLevelSnapshot) {
        self.audio = next;
    }

    /// Toggles audio-reactive ambient light on or off.
    pub fn toggle_ambient_light(&mut self) {
        self.store.ambient_light_enabled = !self.store.ambient_light_enabled;
        if self.store.ambient_light_enabled {
            if self.store.ambient_style == AmbientStyle::Off {
                self.store.ambient_style = AmbientStyle::Reactive;
            }
        } else {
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
        let prev_cond = match &self.weather {
            WeatherState::Ready(w) => Some(w.condition.clone()),
            _ => None,
        };
        if matches!(next, WeatherState::Error) {
            self.trigger_malfunction("weather network error");
        } else if let WeatherState::Ready(ref data) = next {
            if prev_cond.as_deref() != Some(data.condition.as_str()) {
                let low = data.condition.to_ascii_lowercase();
                if low.contains("thunder") || low.contains("storm") {
                    self.pet.express_mood(Mood::Scared);
                    self.maybe_say_event(format!("{} outside! stay cozy inside", data.condition), 4);
                } else if low.contains("rain") || low.contains("drizzle") || low.contains("shower") {
                    self.maybe_say_event("rainy vibes outside right now", 4);
                } else if data.temp_c >= 36 {
                    self.maybe_say_event(format!("{}°C outside!! drink water fam", data.temp_c), 4);
                } else if data.temp_c <= 5 {
                    self.maybe_say_event(format!("brr {}°C outside, stay warm!", data.temp_c), 4);
                }
            }
        }
        self.weather = next;
        self.sync_targets();
        self.sync_contextual_mood();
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
        let kind = crate::providers::clipboard::classify_clip(&text);
        let ts_secs = crate::providers::clipboard::now_unix_secs();
        self.clipboard_items.insert(
            0,
            ClipEntry {
                text,
                time_label,
                kind,
                ts_secs,
            },
        );
        if self.clipboard_items.len() > 200 {
            self.clipboard_items.truncate(200);
        }
        let persisted: Vec<crate::providers::clipboard::PersistedClip> = self
            .clipboard_items
            .iter()
            .map(|c| crate::providers::clipboard::PersistedClip {
                text: c.text.clone(),
                time_label: c.time_label.clone(),
                kind: c.kind,
                ts_secs: c.ts_secs,
            })
            .collect();
        crate::providers::clipboard::save_clip_history(&persisted);
        self.clip_page = 0;
    }

    /// Triggers an angry malfunction reaction for 6 seconds.
    pub fn trigger_malfunction(&mut self, reason: &str) {
        self.malfunction_until = Some(Instant::now() + Duration::from_secs(6));
        self.trigger_situational_sfx(SituationalSfx::ErrorBonk);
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
        self.store.recent_apps = self.recent_apps.clone();
    }

    /// Updates idle duration, clock, vitals, privacy, audio, dev status, screen time, and AI streak.
    #[allow(clippy::too_many_arguments)]
    pub fn on_heartbeat(
        &mut self,
        idle_ms: u32,
        local_now: LocalDateTime,
        vitals: SystemVitals,
        privacy: PrivacySnapshot,
        volume: Option<MasterVolumeSnapshot>,
        devices: Option<Vec<AudioOutputDevice>>,
        dev: Option<DevSnapshot>,
        foreground_exe: Option<&str>,
        running_ai: HashSet<String>,
        codex_quota_pct: Option<u8>,
        opencode_today: Option<OpenCodeTodayStats>,
    ) {
        let now = Instant::now();
        let elapsed_s = now.duration_since(self.last_screen_tick).as_secs().min(10) as u32;
        self.last_screen_tick = now;

        let today = local_now.date_key();
        let today_days = ymd_to_days(local_now.year, local_now.month, local_now.day);
        if self.now_local.date_key() != today {
            self.store.compact_screen_history(today_days);
        }
        if self.store.ai_wall_date != today {
            // Seed wall-clock baseline from existing today AI records before adding this tick.
            let max_existing = self
                .store
                .screen_daily
                .iter()
                .filter(|e| e.date == today && e.is_ai)
                .map(|e| e.secs)
                .max()
                .unwrap_or(0);
            self.store.ai_wall_date = today.clone();
            self.store.ai_wall_secs = max_existing;
        }

        if codex_quota_pct.is_some() {
            self.codex_quota_pct = codex_quota_pct;
        }
        if opencode_today.is_some() {
            self.opencode_today = opencode_today;
        }

        let mut fg_game: Option<&'static str> = None;
        if idle_ms < SLEEP_IDLE_MS && elapsed_s > 0 {
            let mut fg_is_ai = false;
            if let Some(path) = foreground_exe {
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !stem.is_empty()
                    && !stem.eq_ignore_ascii_case("koko")
                    && !stem.eq_ignore_ascii_case("koko-app")
                {
                    let label = pretty_exe_label(stem);
                    let is_ai = classify_ai_app(stem).is_some();
                    fg_is_ai = is_ai;
                    self.add_screen_time(&today, &label, elapsed_s, is_ai);
                    if let Some(game_name) = classify_game_app(stem) {
                        fg_game = Some(game_name);
                        self.game_active_secs = self.game_active_secs.saturating_add(elapsed_s);
                    }
                }
            }
            // Only credit AI wall-clock time when an AI app is actually the active foreground window
            // (prevents idle background AI apps from double-counting identical hours).
            if fg_is_ai {
                self.store.ai_wall_secs = self.store.ai_wall_secs.saturating_add(elapsed_s);
            }
            if self.mode == IslandMode::Expanded && self.active_tab == IslandTab::Games {
                self.game_active_secs = self.game_active_secs.saturating_add(elapsed_s);
                if self.game_active_secs >= 240 {
                    self.maybe_roast_overgaming(None);
                }
            }
        } else if let Some(path) = foreground_exe {
            let stem = std::path::Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            fg_game = classify_game_app(stem);
        }

        // Auto-mute & minimize Koko when a game is active; restore when game closes.
        if let Some(game_name) = fg_game {
            if !self.in_game_mode {
                self.in_game_mode = true;
                self.active_game_name = Some(game_name.to_string());
                self.speech_bubble = None;
                self.pending_audio_cue = None;
                self.sfx_stop_at = None;
                self.mode = IslandMode::Collapsed;
                self.sync_targets();
            }
        } else if self.in_game_mode {
            self.in_game_mode = false;
            self.active_game_name = None;
            self.sync_targets();
        }
        self.running_ai_apps = running_ai;

        if now.duration_since(self.last_save_tick) >= Duration::from_secs(30) {
            self.last_save_tick = now;
            self.store.save();
        }

        let was_sleeping = self.user_idle_ms >= SLEEP_IDLE_MS || self.pet.mood == Mood::Sleepy;
        let was_privacy_active = self.privacy.mic_active || self.privacy.cam_active;
        self.user_idle_ms = idle_ms;
        self.now_local = local_now;
        self.vitals = vitals;
        self.privacy = privacy;
        if !was_privacy_active && (privacy.mic_active || privacy.cam_active) {
            self.pet.on_pet();
            self.trigger_cycled_sfx(&[
                SituationalSfx::MysterySpy,
                SituationalSfx::Faaah,
                SituationalSfx::SaxChill,
            ]);
            self.maybe_say_event("cam or mic live! staying muted for u", 3);
        }
        if let Some(vol) = volume {
            self.volume = vol;
        }
        if let Some(devs) = devices {
            self.audio_devices = devs;
        }
        if let Some(next_dev) = dev {
            // Detect completed build after active cargo/rustc/npm work.
            match (&self.prev_build, &next_dev.active_build) {
                (None, Some(tool)) => {
                    self.build_started_at = Some(now);
                    self.prev_build = Some(tool.clone());
                    if !self.running_ai_apps.is_empty() {
                        self.trigger_cycled_sfx(&[
                            SituationalSfx::Hype,
                            SituationalSfx::MysterySpy,
                            SituationalSfx::SaxChill,
                        ]);
                    }
                }
                (Some(_tool), None) => {
                    let dur_ok = self
                        .build_started_at
                        .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(3));
                    self.prev_build = None;
                    self.build_started_at = None;
                    if dur_ok {
                        self.pet.on_pet();
                        self.trigger_cycled_sfx(&[
                            SituationalSfx::Win,
                            SituationalSfx::Hype,
                            SituationalSfx::Boom,
                        ]);
                        self.say("build finished, let him cook", 4);
                    }
                }
                _ => {}
            }
            self.dev = next_dev;
        }
        // Update daily AI session streak once today's AI usage crosses 5 minutes (or active today).
        let today_ai_secs: u32 = self
            .screen_time_rows(ScreenTimeRange::Today)
            .into_iter()
            .filter(|e| e.is_ai)
            .map(|e| e.secs)
            .sum();
        if today_ai_secs >= 300 && self.store.last_ai_date != today {
            let prev = parse_ymd_days(&self.store.last_ai_date);
            if prev.is_some_and(|d| today_days - d == 1) {
                self.store.ai_streak_days = self.store.ai_streak_days.saturating_add(1);
            } else {
                self.store.ai_streak_days = 1;
            }
            self.store.last_ai_date = today;
        }
        if self.user_idle_ms >= SLEEP_IDLE_MS && self.store.pet_energy > 20 && idle_ms % 60_000 < 2500 {
            self.store.pet_energy = self.store.pet_energy.saturating_sub(1);
        }
        if was_sleeping && idle_ms < 2_000 {
            self.pet.on_wake_scared();
            self.say("hus hus huss!!", 4);
            let gap = self.store.interact_freq.talk_secs().unwrap_or(180);
            self.next_talk_at = now + Duration::from_secs(gap);
        } else if let Some(interval_secs) = self.store.interact_freq.talk_secs() {
            if self.is_visible
                && self.store.koko_talk_enabled
                && !self.is_onboarding()
                && self.pet.mood != Mood::Sleepy
                && self.active_speech().is_none()
                && now >= self.next_talk_at
            {
                self.say_contextual(4);
                if idle_ms >= BORED_IDLE_MS && self.store.pet_energy < 35 {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::SadAwe,
                        SituationalSfx::Faaah,
                        SituationalSfx::SaxChill,
                    ]);
                } else if (self.now_local.hour >= 22 || self.now_local.hour < 5)
                    && self.metrics.cpu_pct < 60
                {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::SaxChill,
                        SituationalSfx::MysterySpy,
                        SituationalSfx::SadAwe,
                    ]);
                } else {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::MysterySpy,
                        SituationalSfx::SaxChill,
                        SituationalSfx::Hype,
                        SituationalSfx::Faaah,
                    ]);
                }
                self.next_talk_at = now + Duration::from_secs(interval_secs);
            }
        }
        if self.is_visible {
            self.pet.trigger_idle_heartbeat(self.is_hovered);
        }
        self.sync_contextual_mood();
        self.reset_clock();
    }

    fn add_screen_time(&mut self, date: &str, name: &str, secs: u32, is_ai: bool) {
        let today_days = ymd_to_days(self.now_local.year, self.now_local.month, self.now_local.day);
        if self.hourly_screen_day != today_days {
            self.hourly_screen_secs = [0; 24];
            self.hourly_screen_day = today_days;
        }
        let hr = (self.now_local.hour as usize).min(23);
        if parse_ymd_days(date) == Some(today_days) {
            self.hourly_screen_secs[hr] = self.hourly_screen_secs[hr].saturating_add(secs);
        }
        if let Some(entry) = self
            .store
            .screen_daily
            .iter_mut()
            .find(|e| e.date == date && e.name.eq_ignore_ascii_case(name))
        {
            entry.secs = entry.secs.saturating_add(secs);
            entry.is_ai |= is_ai;
        } else {
            self.store.screen_daily.push(DailyScreenEntry {
                date: date.to_string(),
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
        if self.mini_game.active
            && (self.active_tab == IslandTab::Home
                || (self.active_tab == IslandTab::Games
                    && self.games_sub_view == GamesSubView::StarCatch))
        {
            let arena = if self.active_tab == IslandTab::Games {
                layout.games_arena
            } else {
                layout.game_arena
            };
            let aw = (arena.right - arena.left).max(1.0);
            self.mini_game.paddle_x = ((x_dip - arena.left) / aw).clamp(0.08, 0.92);
        }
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
            self.sys_sub_view,
            self.focus_sub_view,
            self.games_sub_view,
            self.ai_sub_view,
            self.dock_sub_view,
            self.media.has_track(),
            self.is_onboarding(),
            self.is_update_required(),
            self.mini_game.active,
            self.chess_game.started,
            self.creator_mode.is_some(),
            x_dip,
            y_dip,
        );

        let leaving_input = !matches!(
            zone,
            HitZone::TodoInput
                | HitZone::CalNoteInput
                | HitZone::WeatherCityInput
                | HitZone::NameInput
                | HitZone::DevRepoInput
                | HitZone::CreatorNameInput
                | HitZone::AgentInput
        ) && self.active_input.is_some();
        if leaving_input {
            self.active_input = None;
        }

        let was_sleepy = self.pet.mood == Mood::Sleepy || self.user_idle_ms >= SLEEP_IDLE_MS;
        if was_sleepy && zone != HitZone::None {
            self.user_idle_ms = 0;
            self.pet.on_wake_scared();
            self.say("hus hus huss!!", 4);
        }

        let action = match zone {
            HitZone::UpdateNow => {
                if !matches!(
                    self.update,
                    UpdateState::Downloading { .. }
                        | UpdateState::Installing(_)
                        | UpdateState::ReadyToRestart
                ) {
                    UiAction::InstallUpdate
                } else {
                    UiAction::None
                }
            }
            HitZone::UpdateOpenGitHub => UiAction::OpenUrl(RELEASES_PAGE_URL.to_string()),
            HitZone::None | HitZone::Island => {
                if self.mode == IslandMode::Collapsed && zone == HitZone::Island {
                    if self.has_active_notif_toast() {
                        self.active_notif_toast = None;
                        self.active_tab = IslandTab::System;
                        self.sys_sub_view = SystemSubView::Notif;
                    }
                    self.set_mode(IslandMode::Expanded);
                }
                UiAction::None
            }
            HitZone::Pet => {
                let was_angry = self.malfunction_until.is_some();
                self.malfunction_until = None;
                self.pet.on_pet();
                if was_angry {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::Faaah,
                        SituationalSfx::ErrorBonk,
                        SituationalSfx::Boom,
                    ]);
                } else if self.privacy.mic_active || self.privacy.cam_active {
                    self.trigger_cycled_sfx(&[
                        SituationalSfx::MysterySpy,
                        SituationalSfx::SaxChill,
                        SituationalSfx::Hype,
                    ]);
                }
                if self.store.koko_talk_enabled && !self.is_onboarding() {
                    self.say_contextual(4);
                }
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
            HitZone::HomeStyleCycle => {
                let next = match self.store.collapsed_style {
                    CollapsedStyle::Standard => CollapsedStyle::EyesOnly,
                    CollapsedStyle::EyesOnly => CollapsedStyle::ThinBar,
                    CollapsedStyle::ThinBar => CollapsedStyle::Standard,
                };
                self.set_collapsed_style(next);
                UiAction::None
            }
            HitZone::NameInput => {
                self.active_input = Some(InputTarget::UserName);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::NameSave => {
                self.commit_name_draft();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::HomeSkinCycle => {
                self.cycle_skin();
                self.pet.on_pet();
                let label = self.active_skin_label().to_string();
                self.say(format!("{label} skin unlocked, fresh"), 3);
                UiAction::None
            }
            HitZone::HomeThemeCycle => {
                self.cycle_theme();
                let label = self.active_theme_label().to_string();
                self.say(format!("{label} theme enabled"), 3);
                UiAction::None
            }
            HitZone::SetInteractFreq(idx) => {
                if let Some(&freq) = InteractionFreq::ALL.get(idx) {
                    self.store.interact_freq = freq;
                    if let Some(secs) = freq.talk_secs() {
                        self.next_talk_at = Instant::now() + Duration::from_secs(secs);
                    }
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::OpenSettingsApp => UiAction::OpenSettingsWindow,
            HitZone::TopIcon(idx) => {
                match idx {
                    0 => self.active_tab = IslandTab::Home,
                    1 => {
                        self.active_tab = IslandTab::System;
                        self.sys_sub_view = SystemSubView::Stats;
                    }
                    2 => {
                        self.active_tab = IslandTab::System;
                        self.sys_sub_view = SystemSubView::Weather;
                    }
                    3 => {
                        self.active_tab = IslandTab::System;
                        self.sys_sub_view = SystemSubView::Notif;
                    }
                    4 => {
                        self.active_tab = IslandTab::Focus;
                        self.focus_sub_view = FocusSubView::Timer;
                    }
                    5 => {
                        self.active_tab = IslandTab::Focus;
                        self.focus_sub_view = FocusSubView::Todo;
                    }
                    6 => {
                        self.active_tab = IslandTab::Focus;
                        self.focus_sub_view = FocusSubView::Calendar;
                    }
                    7 => self.active_tab = IslandTab::Games,
                    8 => {
                        self.active_tab = IslandTab::Ai;
                        self.ai_sub_view = AiSubView::AiUsage;
                    }
                    9 => {
                        self.active_tab = IslandTab::Ai;
                        self.ai_sub_view = AiSubView::ScreenTime;
                    }
                    10 => {
                        self.active_tab = IslandTab::Ai;
                        self.ai_sub_view = AiSubView::Agent;
                    }
                    11 => {
                        self.active_tab = IslandTab::Dock;
                        self.dock_sub_view = DockSubView::Apps;
                    }
                    12 => {
                        self.active_tab = IslandTab::Dock;
                        self.dock_sub_view = DockSubView::Shelf;
                    }
                    13 => {
                        self.active_tab = IslandTab::Dock;
                        self.dock_sub_view = DockSubView::Clip;
                    }
                    14 => self.active_tab = IslandTab::Dev,
                    15 => {
                        return UiAction::OpenSettingsWindow;
                    }
                    _ => {}
                }
                self.sync_targets();
                UiAction::None
            }
            HitZone::SetAddSkinOpen => {
                self.creator_mode = Some(CreatorKind::Skin);
                self.creator_name.clear();
                self.creator_shape = CustomSkinShape::CatEars;
                self.creator_color_idx = 0;
                self.active_input = Some(InputTarget::CustomStyleName);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::SetAddThemeOpen => {
                self.creator_mode = Some(CreatorKind::Theme);
                self.creator_name.clear();
                self.creator_bg_idx = 0;
                self.creator_color_idx = 0;
                self.active_input = Some(InputTarget::CustomStyleName);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::SetDelSkin => {
                if let Some(idx) = self.store.active_custom_skin.take() {
                    if idx < self.store.custom_skins.len() {
                        self.store.custom_skins.remove(idx);
                    }
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::SetDelTheme => {
                if let Some(idx) = self.store.active_custom_theme.take() {
                    if idx < self.store.custom_themes.len() {
                        self.store.custom_themes.remove(idx);
                    }
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::CreatorNameInput => {
                self.active_input = Some(InputTarget::CustomStyleName);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::CreatorStyleCycle => {
                match self.creator_mode {
                    Some(CreatorKind::Skin) => self.creator_shape = self.creator_shape.next(),
                    Some(CreatorKind::Theme) => {
                        self.creator_bg_idx = (self.creator_bg_idx + 1) % THEME_BG_PALETTE.len();
                    }
                    None => {}
                }
                UiAction::None
            }
            HitZone::CreatorColor(idx) => {
                if idx < STYLE_PALETTE.len() {
                    self.creator_color_idx = idx;
                }
                UiAction::None
            }
            HitZone::CreatorSave => {
                self.save_custom_style();
                self.active_input = None;
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::CreatorCancel => {
                self.creator_mode = None;
                self.creator_name.clear();
                self.active_input = None;
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::SetVoiceToggle => {
                self.store.voice_tts_enabled = !self.store.voice_tts_enabled;
                self.store.save();
                UiAction::None
            }
            HitZone::SetSfxToggle => {
                self.store.sound_fx_enabled = !self.store.sound_fx_enabled;
                self.store.save();
                if !self.store.sound_fx_enabled {
                    self.pending_stop_sfx = true;
                }
                UiAction::None
            }
            HitZone::HomeTalkToggle => {
                self.store.koko_talk_enabled = !self.store.koko_talk_enabled;
                self.store.save();
                if self.store.koko_talk_enabled {
                    self.say_contextual(4);
                } else {
                    self.speech_bubble = None;
                    self.sync_targets();
                }
                UiAction::None
            }
            HitZone::HomeFeed => {
                self.feed_koko();
                UiAction::None
            }
            HitZone::HomeGameToggle => {
                if self.mini_game.active {
                    self.mini_game.stop();
                } else {
                    self.active_tab = IslandTab::Games;
                    self.games_sub_view = GamesSubView::StarCatch;
                    self.mini_game.start();
                    self.pet.on_pet();
                    self.reset_clock();
                }
                UiAction::None
            }
            HitZone::TttCell(cell) => {
                if let Some(outcome) = self.ttt_game.player_move(cell) {
                    match outcome {
                        Some(true) => {
                            self.store.ttt_wins = self.store.ttt_wins.saturating_add(1);
                            self.store.save();
                            self.pet.express_mood(Mood::Sad);
                            self.trigger_situational_sfx(SituationalSfx::Win);
                            self.say("W dubs! you beat Koko", 4);
                        }
                        None => self.say("draw fr, rematch!", 4),
                        Some(false) => {
                            self.pet.on_pet();
                        }
                    }
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::TttReset => {
                self.ttt_game.reset_board();
                self.reset_clock();
                UiAction::None
            }
            HitZone::ReactPad => {
                if let Some(won) = self.reaction_game.on_click(Instant::now()) {
                    if won {
                        if let Some(ms) = self.reaction_game.best_ms {
                            if self.store.reflex_best_ms == 0 || ms < self.store.reflex_best_ms {
                                self.store.reflex_best_ms = ms;
                                self.store.save();
                            }
                        }
                    }
                    if !self.record_game_round(Some("Reflex")) {
                        self.pet.on_pet();
                        if won {
                            self.trigger_situational_sfx(SituationalSfx::Win);
                        } else if matches!(self.reaction_game.phase, ReactionPhase::TooSoon) {
                            self.trigger_situational_sfx(SituationalSfx::ErrorBonk);
                        }
                    }
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::RunnerArena => {
                if self.runner_game.jump_or_start() {
                    self.pet.on_pet();
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::RunnerToggle => {
                if self.runner_game.active {
                    self.runner_game.stop();
                } else {
                    self.runner_game.start();
                    self.pet.on_pet();
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::ChessEloSet(elo) => {
                self.chess_game.set_elo(elo);
                self.reset_clock();
                UiAction::None
            }
            HitZone::ChessEloDelta(delta) => {
                self.chess_game.adjust_elo(delta);
                self.reset_clock();
                UiAction::None
            }
            HitZone::ChessStart => {
                self.chess_game.start_match();
                if self.chess_game.elo >= 2900 {
                    self.say("3000 ELO locked in, good luck surviving this", 3);
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::ChessCell(sq) => {
                let was_check = self.chess_game.in_check;
                if let Some(outcome) = self.chess_game.click_square(sq) {
                    self.on_chess_outcome(outcome);
                } else if !was_check && self.chess_game.in_check {
                    self.say("check!! bold move fam", 3);
                }
                self.reset_clock();
                UiAction::None
            }
            HitZone::ChessReset => {
                self.chess_game.reset_board();
                self.reset_clock();
                UiAction::None
            }
            HitZone::SnakeDir(dir) => {
                self.snake_game.set_dir(dir);
                self.reset_clock();
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::SnakeToggle => {
                if self.snake_game.active {
                    self.snake_game.stop();
                } else {
                    self.snake_game.start();
                    self.pet.on_pet();
                }
                self.reset_clock();
                UiAction::EnableKeyboardInput(self.snake_game.active)
            }
            HitZone::G2048Dir(dir) => {
                self.slide_2048(dir);
                self.reset_clock();
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::G2048Reset => {
                self.g2048_game.reset();
                self.reset_clock();
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::LeaderboardClear => {
                self.store.leaderboard.clear();
                self.store.save();
                self.say("leaderboard wiped, fresh season!", 3);
                self.reset_clock();
                UiAction::None
            }
            HitZone::Tab(tab) => {
                self.active_tab = tab;
                self.active_input = None;
                self.reset_clock();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::SubTab(idx) => {
                match self.active_tab {
                    IslandTab::System => {
                        if let Some(&sub) = SystemSubView::ALL.get(idx) {
                            self.sys_sub_view = sub;
                        }
                    }
                    IslandTab::Focus => {
                        if let Some(&sub) = FocusSubView::ALL.get(idx) {
                            self.focus_sub_view = sub;
                        }
                    }
                    IslandTab::Games => {
                        if let Some(&sub) = GamesSubView::ALL.get(idx) {
                            self.games_sub_view = sub;
                            if matches!(sub, GamesSubView::Snake | GamesSubView::Game2048) {
                                self.active_input = None;
                                self.reset_clock();
                                return UiAction::EnableKeyboardInput(true);
                            }
                        }
                    }
                    IslandTab::Dock => {
                        if let Some(&sub) = DockSubView::ALL.get(idx) {
                            self.dock_sub_view = sub;
                        }
                    }
                    _ => {}
                }
                self.active_input = None;
                self.reset_clock();
                UiAction::EnableKeyboardInput(false)
            }
            HitZone::MediaPrev => UiAction::Media(MediaCommand::PrevTrack),
            HitZone::MediaPlayPause => {
                if self.mode == IslandMode::Collapsed
                    && (!self.media.has_track()
                        || self.is_thin_resting()
                        || self.store.collapsed_style == CollapsedStyle::EyesOnly
                        || self.has_active_notif_toast()
                        || self.active_hud_event().is_some()
                        || self.has_volume_osd()
                        || self.active_speech().is_some()
                        || self.active_alert_text().is_some())
                {
                    self.set_mode(IslandMode::Expanded);
                    self.reset_clock();
                    UiAction::None
                } else {
                    self.media.is_playing = !self.media.is_playing;
                    self.sync_contextual_mood();
                    self.reset_clock();
                    UiAction::Media(MediaCommand::TogglePlayPause)
                }
            }
            HitZone::MediaNext => UiAction::Media(MediaCommand::NextTrack),
            HitZone::MediaMute => {
                if let Some(vol) = toggle_system_mute() {
                    self.volume = vol;
                    self.volume_osd_until = Some(Instant::now() + Duration::from_secs(2));
                    self.reset_clock();
                }
                UiAction::None
            }
            HitZone::AudioOutputCycle => {
                self.audio_devices = list_output_devices();
                UiAction::OpenSoundSettings
            }
            HitZone::HomeStartFocus => {
                self.focus.start_minutes(self.store.focus_minutes);
                self.active_tab = IslandTab::Focus;
                self.focus_sub_view = FocusSubView::Timer;
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::HomeBreathe => {
                self.breathe.toggle();
                if self.breathe.active {
                    self.trigger_situational_sfx(SituationalSfx::SaxChill);
                }
                self.active_tab = IslandTab::Focus;
                self.focus_sub_view = FocusSubView::Timer;
                self.sync_contextual_mood();
                self.reset_clock();
                UiAction::None
            }
            HitZone::StatToggle(idx) => {
                if idx < 6 {
                    self.store.metrics_enabled[idx] = !self.store.metrics_enabled[idx];
                    self.store.save();
                    self.sync_targets();
                    self.reset_clock();
                }
                UiAction::None
            }
            HitZone::StatAlertsToggle => {
                self.store.alerts_enabled = !self.store.alerts_enabled;
                self.store.save();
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
            HitZone::AgentDownload => {
                if !matches!(self.agent_status, AgentStatus::Downloading { .. }) {
                    UiAction::AgentDownload
                } else {
                    UiAction::None
                }
            }
            HitZone::AgentUnload => UiAction::AgentUnload,
            HitZone::AgentInput => {
                self.active_input = Some(InputTarget::AgentPrompt);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::AgentMicToggle => UiAction::AgentMicToggle,
            HitZone::AgentSend => self.submit_agent_prompt(),
            HitZone::AgentConfirmRun => {
                if let Some(AgentAction::RunCmd(cmd)) = self.agent_pending_action.take() {
                    self.agent_last_reply = format!("Ran: {cmd}");
                    self.say("running command!", 2);
                    UiAction::RunShellCommand(cmd)
                } else {
                    UiAction::None
                }
            }
            HitZone::AgentConfirmCancel => {
                self.agent_pending_action = None;
                self.agent_last_reply = "cancelled, no cap".to_string();
                UiAction::None
            }
            HitZone::AiBudget(idx) => {
                if let Some(&mins) = AI_BUDGET_PRESETS_MIN.get(idx) {
                    self.store.ai_budget_minutes = mins;
                    self.store.save();
                }
                UiAction::None
            }
            HitZone::ScreenRange(range) => {
                self.screen_range = range;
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
                let idx = self.scroll_notif.saturating_add(row);
                if idx < self.notifications.items.len() {
                    let removed = self.notifications.items.remove(idx);
                    let max_off = self.notifications.items.len().saturating_sub(4);
                    self.scroll_notif = self.scroll_notif.min(max_off);
                    return UiAction::DismissNotification(removed.id);
                }
                UiAction::None
            }
            HitZone::ClipCaptureToggle => {
                self.clipboard_capture_enabled = !self.clipboard_capture_enabled;
                self.store.clipboard_capture_enabled = self.clipboard_capture_enabled;
                self.store.save();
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
                if self.breathe.active {
                    self.trigger_situational_sfx(SituationalSfx::SaxChill);
                }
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
                    self.store.recent_apps.clear();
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
            HitZone::AppSearch => {
                return UiAction::OpenAppSearch;
            }
            HitZone::ShelfConvert => {
                return UiAction::OpenShelfConverter;
            }
            HitZone::ShelfClearAll => {
                self.shelf_files.clear();
                self.shelf_page = 0;
                self.sync_shelf_to_store();
                UiAction::None
            }
            HitZone::ShelfOpen(row) => {
                let idx = self.shelf_page * 4 + row;
                if let Some(item) = self.shelf_files.get(idx) {
                    self.pet.on_pet();
                    return UiAction::LaunchApp(item.path.clone());
                }
                UiAction::None
            }
            HitZone::ShelfCopy(row) => {
                let idx = self.shelf_page * 4 + row;
                if let Some(item) = self.shelf_files.get(idx) {
                    self.clip_copied_flash_until = Some(Instant::now() + Duration::from_secs(2));
                    return UiAction::CopyClipboard(item.path.clone());
                }
                UiAction::None
            }
            HitZone::ShelfRemove(row) => {
                let idx = self.shelf_page * 4 + row;
                if idx < self.shelf_files.len() {
                    self.shelf_files.remove(idx);
                    self.sync_shelf_to_store();
                    let max_p = self.shelf_total_pages().saturating_sub(1);
                    if self.shelf_page > max_p {
                        self.shelf_page = max_p;
                    }
                }
                UiAction::None
            }
            HitZone::ShelfPrevPage => {
                self.shelf_page = self.shelf_page.saturating_sub(1);
                UiAction::None
            }
            HitZone::ShelfNextPage => {
                let total = self.shelf_total_pages();
                if self.shelf_page + 1 < total {
                    self.shelf_page += 1;
                }
                UiAction::None
            }
            HitZone::DevRepoInput => {
                self.active_input = Some(InputTarget::DevRepo);
                UiAction::EnableKeyboardInput(true)
            }
            HitZone::DevRepoApply => {
                self.commit_dev_repo_draft();
                UiAction::RefreshDev
            }
            HitZone::DevRefresh => UiAction::RefreshDev,
            HitZone::DevCheckUpdate => {
                self.manual_update_check = true;
                self.update = UpdateState::Checking;
                UiAction::RecheckUpdate
            }
            HitZone::DevOpenPort(idx) => {
                if let Some(p) = self.dev.ports.get(idx) {
                    return UiAction::LaunchApp(format!("http://127.0.0.1:{}", p.port));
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
            InputTarget::UserName => &mut self.name_draft,
            InputTarget::DevRepo => &mut self.dev_repo_draft,
            InputTarget::CustomStyleName => &mut self.creator_name,
            InputTarget::AgentPrompt => &mut self.agent_input,
        };
        if buf.chars().count() < 64 {
            buf.push(ch);
        }
    }

    /// Handles keyboard input for active text fields, Koko Run, Snake, and 2048.
    pub fn on_key_action(&mut self, vk: u16) -> UiAction {
        let Some(target) = self.active_input else {
            if self.mode == IslandMode::Expanded && self.active_tab == IslandTab::Games {
                let grid_dir = match vk {
                    0x26 | 0x57 => Some(GridDir::Up),    // Up / W
                    0x27 | 0x44 => Some(GridDir::Right), // Right / D
                    0x28 | 0x53 => Some(GridDir::Down),  // Down / S
                    0x25 | 0x41 => Some(GridDir::Left),  // Left / A
                    _ => None,
                };
                match self.games_sub_view {
                    GamesSubView::KokoRun if matches!(vk, 0x20 | 0x26 | 0x57) => {
                        if self.runner_game.jump_or_start() {
                            self.pet.on_pet();
                        }
                        self.reset_clock();
                    }
                    GamesSubView::Snake => {
                        if let Some(d) = grid_dir {
                            self.snake_game.set_dir(d);
                            self.reset_clock();
                        }
                    }
                    GamesSubView::Game2048 => {
                        if let Some(d) = grid_dir {
                            self.slide_2048(d);
                            self.reset_clock();
                        }
                    }
                    _ => {}
                }
            }
            return UiAction::None;
        };
        match vk {
            0x08 => {
                let buf = match target {
                    InputTarget::Todo => &mut self.todo_draft,
                    InputTarget::CalendarNote => &mut self.cal_note_draft,
                    InputTarget::WeatherCity => &mut self.weather_city_draft,
                    InputTarget::UserName => &mut self.name_draft,
                    InputTarget::DevRepo => &mut self.dev_repo_draft,
                    InputTarget::CustomStyleName => &mut self.creator_name,
                    InputTarget::AgentPrompt => &mut self.agent_input,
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
                    InputTarget::UserName => {
                        self.commit_name_draft();
                        UiAction::EnableKeyboardInput(false)
                    }
                    InputTarget::DevRepo => {
                        self.commit_dev_repo_draft();
                        UiAction::RefreshDev
                    }
                    InputTarget::CustomStyleName => {
                        self.save_custom_style();
                        UiAction::EnableKeyboardInput(false)
                    }
                    InputTarget::AgentPrompt => self.submit_agent_prompt(),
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

    fn commit_dev_repo_draft(&mut self) {
        self.store.watched_repo = self.dev_repo_draft.trim().to_string();
        self.store.save();
    }

    pub fn cycle_skin(&mut self) {
        if let Some(idx) = self.store.active_custom_skin {
            if idx + 1 < self.store.custom_skins.len() {
                self.store.active_custom_skin = Some(idx + 1);
            } else {
                self.store.active_custom_skin = None;
                self.store.pet_skin = crate::settings::PetSkin::Classic;
            }
        } else if self.store.pet_skin == crate::settings::PetSkin::Ghost
            && !self.store.custom_skins.is_empty()
        {
            self.store.active_custom_skin = Some(0);
        } else {
            self.store.pet_skin = self.store.pet_skin.next();
        }
        self.store.save();
    }

    fn record_game_round(&mut self, game_name: Option<&str>) -> bool {
        self.game_play_rounds = self.game_play_rounds.saturating_add(1);
        if self.game_play_rounds >= 4 {
            return self.maybe_roast_overgaming(game_name);
        }
        false
    }

    fn maybe_roast_overgaming(&mut self, game_name: Option<&str>) -> bool {
        let now = Instant::now();
        let cooldown_ok = self
            .last_overgame_roast_at
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(600));
        if !cooldown_ok {
            return false;
        }
        self.last_overgame_roast_at = Some(now);
        self.game_play_rounds = 0;
        self.game_active_secs = 0;
        let _ = self.trigger_situational_sfx(SituationalSfx::Overgame);
        let msg = if let Some(game) = game_name {
            format!("oh my... {game} nonstop fr?? go touch grass for 5m fam")
        } else {
            match (now.elapsed().as_nanos() as usize) % 3 {
                0 => "oh my... too much gaming rn! rest ur eyes for 5 mins fam".to_string(),
                1 => "bro touch grass rq, ur keyboard is actually begging for mercy".to_string(),
                _ => "caught in 4k spamming games nonstop, pause & grab water twin".to_string(),
            }
        };
        if self.store.koko_talk_enabled && !self.is_onboarding() {
            self.say(msg, 5);
        }
        true
    }

    fn on_snake_finished(&mut self, summary: SnakeSummary) {
        let roasted = self.record_game_round(Some("Snake"));
        let new_best = summary.score > self.store.snake_best;
        if new_best {
            self.store.snake_best = summary.score;
        }
        let today = self.now_local.date_key();
        self.store.record_leaderboard("Snake", summary.score, &today);
        self.store.pet_energy = self.store.pet_energy.saturating_add(6).min(100);
        self.store.save();
        if !roasted {
            if new_best && summary.score >= 30 {
                self.pet.on_celebrate();
                self.trigger_cycled_sfx(&[
                    SituationalSfx::Win,
                    SituationalSfx::Hype,
                    SituationalSfx::Boom,
                ]);
                self.say(
                    format!("NEW PR! Snake {} pts ({} apples)!", summary.score, summary.apples),
                    4,
                );
            } else {
                self.pet.express_mood(Mood::Sad);
                self.trigger_cycled_sfx(&[
                    SituationalSfx::ErrorBonk,
                    SituationalSfx::Faaah,
                    SituationalSfx::SadAwe,
                ]);
                self.say(
                    format!("snake bonked at {} pts (best {})", summary.score, self.store.snake_best),
                    4,
                );
            }
        }
    }

    fn slide_2048(&mut self, dir: GridDir) {
        let res = self.g2048_game.slide(dir);
        if !res.moved {
            return;
        }
        let score = self.g2048_game.score;
        if score > self.store.g2048_best {
            self.store.g2048_best = score;
        }
        if res.newly_won_2048 {
            self.pet.on_celebrate();
            self.trigger_cycled_sfx(&[
                SituationalSfx::Win,
                SituationalSfx::Hype,
                SituationalSfx::Boom,
            ]);
            self.say("2048 UNLOCKED!! legendary brain energy", 4);
        } else if res.merged_max >= 128 {
            self.pet.on_pet();
        }
        if res.game_over {
            let today = self.now_local.date_key();
            self.store.record_leaderboard("2048", score, &today);
            self.store.save();
            if !self.record_game_round(Some("2048")) {
                self.pet.express_mood(Mood::Sad);
                self.say(
                    format!("2048 game over: {score} pts (best {})", self.store.g2048_best),
                    4,
                );
            }
        }
    }

    fn on_chess_outcome(&mut self, outcome: ChessOutcome) {
        match outcome {
            ChessOutcome::WhiteWins => {
                self.store.chess_wins = self.store.chess_wins.saturating_add(1);
                let today = self.now_local.date_key();
                self.store
                    .record_leaderboard(&format!("Chess {}", self.chess_game.elo), self.chess_game.elo as u32, &today);
                self.store.save();
                self.pet.express_mood(Mood::Sad);
                self.trigger_cycled_sfx(&[
                    SituationalSfx::Win,
                    SituationalSfx::Hype,
                    SituationalSfx::Boom,
                ]);
                self.say("checkmate!! you cooked grandmaster Koko", 4);
            }
            ChessOutcome::BlackWins => {
                self.pet.on_celebrate();
                self.trigger_cycled_sfx(&[
                    SituationalSfx::ErrorBonk,
                    SituationalSfx::Faaah,
                    SituationalSfx::SadAwe,
                ]);
                self.say("checkmate! Koko grandmaster era fr", 4);
            }
            ChessOutcome::Draw => self.say("stalemate draw, run it back!", 4),
        }
    }

    pub fn cycle_theme(&mut self) {
        if let Some(idx) = self.store.active_custom_theme {
            if idx + 1 < self.store.custom_themes.len() {
                self.store.active_custom_theme = Some(idx + 1);
            } else {
                self.store.active_custom_theme = None;
                self.store.theme_preset = crate::settings::ThemePreset::Obsidian;
            }
        } else if self.store.theme_preset == crate::settings::ThemePreset::Emerald
            && !self.store.custom_themes.is_empty()
        {
            self.store.active_custom_theme = Some(0);
        } else {
            self.store.theme_preset = self.store.theme_preset.next();
        }
        self.store.save();
    }

    pub fn save_custom_style(&mut self) {
        let color_rgb = STYLE_PALETTE[self.creator_color_idx % STYLE_PALETTE.len()];
        let trimmed = self.creator_name.trim().to_string();
        match self.creator_mode {
            Some(CreatorKind::Skin) => {
                let name = if trimmed.is_empty() {
                    format!("Custom {}", self.store.custom_skins.len() + 1)
                } else {
                    trimmed
                };
                self.store.custom_skins.push(CustomPetSkin {
                    name,
                    shape: self.creator_shape,
                    color_rgb,
                });
                self.store.active_custom_skin = Some(self.store.custom_skins.len() - 1);
                self.store.save();
                self.pet.on_pet();
            }
            Some(CreatorKind::Theme) => {
                let name = if trimmed.is_empty() {
                    format!("Theme {}", self.store.custom_themes.len() + 1)
                } else {
                    trimmed
                };
                let (_, r, g, b) = THEME_BG_PALETTE[self.creator_bg_idx % THEME_BG_PALETTE.len()];
                self.store.custom_themes.push(CustomThemePreset {
                    name,
                    bg_rgb: (r, g, b),
                    accent_rgb: color_rgb,
                });
                self.store.active_custom_theme = Some(self.store.custom_themes.len() - 1);
                self.store.save();
            }
            None => {}
        }
        self.creator_mode = None;
        self.creator_name.clear();
    }

    fn commit_name_draft(&mut self) {
        let trimmed = self.name_draft.trim();
        let name = if trimmed.is_empty() {
            "Bestie".to_string()
        } else {
            trimmed.to_string()
        };
        self.name_draft.clear();
        self.store.user_name = Some(name.clone());
        self.store.save();
        self.pending_stop_sfx = true;
        self.sfx_stop_at = None;
        self.pet.on_pet();
        self.say(format!("W {name}! let's cook frfr"), 4);
    }

    fn record_focus_completion(&mut self) {
        let today_key = self.now_local.date_key();
        let today_days = ymd_to_days(self.now_local.year, self.now_local.month, self.now_local.day);
        if self.store.last_focus_date == today_key {
            self.store.focus_sessions_today = self.store.focus_sessions_today.saturating_add(1);
        } else {
            let prev_days = parse_ymd_days(&self.store.last_focus_date);
            if prev_days.is_some_and(|d| today_days - d == 1) {
                self.store.focus_streak_days = self.store.focus_streak_days.saturating_add(1);
            } else {
                self.store.focus_streak_days = 1;
            }
            self.store.last_focus_date = today_key;
            self.store.focus_sessions_today = 1;
        }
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
        if self.is_update_required() && mode == IslandMode::Collapsed {
            self.mode = IslandMode::Expanded;
            self.sync_targets();
            return;
        }
        self.mode = mode;
        if mode == IslandMode::Collapsed {
            self.thin_peek_active = false;
            self.thin_leave_at = None;
            if self.is_onboarding() {
                self.pending_stop_sfx = true;
                self.sfx_stop_at = None;
            }
        } else if self.is_onboarding() && self.store.sound_fx_enabled {
            self.pending_audio_cue = Some(AudioCue::OnboardingMusic);
            self.sfx_stop_at = Some(Instant::now() + MAX_AUDIO_DURATION);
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
        } else if self.has_active_notif_toast()
            || self.active_hud_event().is_some()
            || self.has_volume_osd()
            || self.active_speech().is_some()
        {
            self.width.target = COLLAPSED_NOTIF_W_DIP;
            self.height.target = COLLAPSED_MEDIA_H_DIP;
            self.radius.target = COLLAPSED_MEDIA_RADIUS_DIP;
        } else if self.active_alert_text().is_some() {
            self.width.target = COLLAPSED_WEATHER_W_DIP;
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
        let viewing_games = self.mode == IslandMode::Expanded && self.active_tab == IslandTab::Games;
        let target_mood = if self.is_update_required()
            || self.malfunction_until.is_some_and(|until| now < until)
        {
            Mood::Angry
        } else if let Some(ev) = self.active_hud_event() {
            match ev.kind {
                HudKind::Wifi | HudKind::Bluetooth if !ev.active => Mood::Sad,
                HudKind::Volume if !ev.active || ev.level_pct == Some(0) => Mood::Sad,
                HudKind::Volume if ev.level_pct.is_some_and(|v| v >= 85) => Mood::Excited,
                HudKind::Wifi | HudKind::Bluetooth | HudKind::Power if ev.active => Mood::Happy,
                HudKind::CapsLock if ev.active => Mood::Excited,
                _ => Mood::Curious,
            }
        } else if (viewing_games
            && self.games_sub_view == GamesSubView::Reaction
            && matches!(self.reaction_game.phase, ReactionPhase::Go(_)))
            || (self.mini_game.active
                && (self.active_tab == IslandTab::Home
                    || (viewing_games && self.games_sub_view == GamesSubView::StarCatch)))
            || (viewing_games
                && self.games_sub_view == GamesSubView::KokoRun
                && self.runner_game.active)
            || (viewing_games
                && self.games_sub_view == GamesSubView::Snake
                && self.snake_game.active)
            || (viewing_games
                && self.games_sub_view == GamesSubView::Game2048
                && self.g2048_game.won_2048
                && !self.g2048_game.game_over)
        {
            Mood::Excited
        } else if (viewing_games
            && self.games_sub_view == GamesSubView::Snake
            && self.snake_game.game_over)
            || (viewing_games
                && self.games_sub_view == GamesSubView::Game2048
                && self.g2048_game.game_over)
        {
            Mood::Sad
        } else if viewing_games && self.games_sub_view == GamesSubView::Chess {
            match self.chess_game.outcome {
                Some(ChessOutcome::WhiteWins) => Mood::Sad,
                Some(ChessOutcome::BlackWins) => Mood::Excited,
                Some(ChessOutcome::Draw) => Mood::Calm,
                None if self.chess_game.in_check && !self.chess_game.is_white_turn() => {
                    Mood::Scared
                }
                None if self.chess_game.in_check => Mood::Excited,
                None if self.chess_game.koko_think_at.is_some() => Mood::Curious,
                None => Mood::Focused,
            }
        } else if viewing_games
            && self.games_sub_view == GamesSubView::KokoRun
            && self.runner_game.game_over
        {
            Mood::Sad
        } else if viewing_games && self.games_sub_view == GamesSubView::TicTacToe {
            match self.ttt_game.outcome {
                Some(Some(true)) => Mood::Sad,
                Some(Some(false)) => Mood::Excited,
                Some(None) => Mood::Calm,
                None if self.ttt_game.koko_think_at.is_some() => Mood::Curious,
                None => Mood::Focused,
            }
        } else if self.breathe.active {
            Mood::Calm
        } else if self.metrics.cpu_pct >= 88 || self.metrics.ram_pct >= 90 {
            Mood::Angry
        } else if self.metrics.battery_pct.is_some_and(|b| b <= 20)
            && self.metrics.ac_online == Some(false)
        {
            Mood::Sleepy
        } else if self.privacy.cam_active || self.privacy.mic_active {
            Mood::Curious
        } else if self.focus.running || self.dev.active_build.is_some() {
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
        } else if self.store.pet_energy <= 20 {
            Mood::Sad
        } else {
            Mood::Focused
        };

        self.pet.roblox_eyes = is_huss_media(&self.media);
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
        if self.is_update_required() {
            self.is_visible = true;
            self.mode = IslandMode::Expanded;
            self.sync_targets();
            return;
        }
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

fn is_huss_media(media: &MediaSnapshot) -> bool {
    if !media.has_track() {
        return false;
    }
    let title = media.title.to_ascii_lowercase();
    let artist = media.artist.to_ascii_lowercase();
    title.contains("huss")
        || artist.contains("huss")
        || title.contains("hus hus")
        || artist.contains("hus hus")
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

    #[test]
    fn aggregates_screen_time_across_today_week_month_overall() {
        let now = LocalDateTime {
            year: 2026,
            month: 12,
            day: 16,
            hour: 12,
            minute: 0,
        };
        let mut state = AppState::new(false, now);
        state.store.screen_daily = vec![
            DailyScreenEntry {
                date: "2026-12-16".to_string(),
                name: "Antigravity".to_string(),
                secs: 600,
                is_ai: true,
            },
            DailyScreenEntry {
                date: "2026-12-12".to_string(),
                name: "Antigravity".to_string(),
                secs: 1200,
                is_ai: true,
            },
            DailyScreenEntry {
                date: "2026-11-25".to_string(),
                name: "Codex".to_string(),
                secs: 1800,
                is_ai: true,
            },
        ];
        state.store.screen_older = vec![ScreenTimeEntry {
            name: "Antigravity".to_string(),
            secs: 3600,
            is_ai: true,
        }];

        let sum_for = |r| state.screen_time_rows(r).iter().map(|s| s.secs).sum::<u32>();
        assert_eq!(sum_for(ScreenTimeRange::Today), 600);
        assert_eq!(sum_for(ScreenTimeRange::Week), 1800);
        assert_eq!(sum_for(ScreenTimeRange::Month), 3600);
        assert_eq!(sum_for(ScreenTimeRange::Overall), 7200);
    }

    #[test]
    fn scared_wake_triggers_hus_speech_and_huss_triggers_roblox_eyes() {
        let now = LocalDateTime::default();
        let mut state = AppState::new(false, now);

        // Enter sleep state on idle heartbeat.
        state.on_heartbeat(
            SLEEP_IDLE_MS + 1000,
            now,
            SystemVitals::default(),
            PrivacySnapshot::default(),
            None,
            None,
            None,
            None,
            HashSet::new(),
            None,
            None,
        );
        assert_eq!(state.pet.mood, Mood::Sleepy);

        // Wake up suddenly -> scared + "hus hus huss!!" + HusSfx audio cue
        state.on_heartbeat(
            100,
            now,
            SystemVitals::default(),
            PrivacySnapshot::default(),
            None,
            None,
            None,
            None,
            HashSet::new(),
            None,
            None,
        );
        assert_eq!(state.pet.mood, Mood::Scared);
        assert_eq!(state.active_speech(), Some("hus hus huss!!"));
        assert_eq!(state.take_audio_cue(), Some(AudioCue::HusSfx));

        // Playing huss huss huss audio turns on Roblox eyes.
        let mut media = MediaSnapshot::default();
        media.title = "Huss Huss Huss Remix".to_string();
        media.is_playing = true;
        state.set_media(media);
        assert!(state.pet.roblox_eyes);

        // Drag-and-drop shelf keeps paths in memory under Dock -> File Shelf.
        state.on_files_dropped(vec!["C:\\tmp\\demo.txt".to_string()]);
        assert_eq!(state.active_tab, IslandTab::Dock);
        assert_eq!(state.dock_sub_view, DockSubView::Shelf);
        assert_eq!(state.shelf_files.len(), 1);
        assert_eq!(state.shelf_files[0].name, "demo.txt");

        // Situational untouched/idle dialogue avoids repeating lines back-to-back.
        let ctx = SpeechContext {
            user_name: Some("Ankit"),
            idle_secs: 25,
            ..Default::default()
        };
        let q1 = state.pet.pick_contextual_line(&ctx).0;
        let q2 = state.pet.pick_contextual_line(&ctx).0;
        let q3 = state.pet.pick_contextual_line(&ctx).0;
        assert_ne!(q1, q2);
        assert_ne!(q2, q3);
        assert_ne!(q1, q3);

        // Situational meme SFX: respects 10-minute cooldown and 5s hard cutoff.
        state.store.user_name = Some("Ankit".to_string());
        state.store.sound_fx_enabled = true;
        state.media.is_playing = false;
        state.privacy.mic_active = false;
        state.audio.peak = 0.0;
        state.sfx_stop_at = None;
        state.pet.mood = Mood::Calm;
        let _ = state.take_audio_cue();
        assert!(state.trigger_situational_sfx(SituationalSfx::Boom));
        assert_eq!(
            state.take_audio_cue(),
            Some(AudioCue::Situational(SituationalSfx::Boom))
        );
        // Immediate second trigger is blocked by the 10-minute cooldown.
        assert!(!state.trigger_situational_sfx(SituationalSfx::Win));
        assert_eq!(state.take_audio_cue(), None);

        // Expire 5s audio timer -> step() must emit stop_sfx.
        state.sfx_stop_at = Some(Instant::now() - Duration::from_millis(10));
        let _ = state.step();
        assert!(state.take_stop_sfx());

        // Regular 4 SFX (SaxChill/ErrorBonk/MysterySpy/Faaah) use separate 150s cooldown (plus 20s min gap).
        state.last_any_sfx_at = Some(Instant::now() - Duration::from_secs(25));
        assert!(state.trigger_situational_sfx(SituationalSfx::ErrorBonk));
        assert_eq!(
            state.take_audio_cue(),
            Some(AudioCue::Situational(SituationalSfx::ErrorBonk))
        );
        // Immediate follow-up regular SFX blocked by 150s cooldown.
        state.last_any_sfx_at = Some(Instant::now() - Duration::from_secs(25));
        assert!(!state.trigger_situational_sfx(SituationalSfx::SaxChill));

        // Mandatory GitHub update blocker locks collapse and prevents hiding.
        state.set_update_state(UpdateState::Required(
            crate::providers::updater::ReleaseInfo {
                version: "9.9.9".to_string(),
                build_rev: 99,
                tag: "v9.9.9.99".to_string(),
                sha: "abc1234".to_string(),
                sha256: None,
                download_url: "https://github.com/Ankit-Mahadani/koko/releases/latest/download/koko.exe"
                    .to_string(),
            },
        ));
        assert!(state.is_update_required());
        state.set_mode(IslandMode::Collapsed);
        assert_eq!(state.mode, IslandMode::Expanded);
        state.update = UpdateState::UpToDate;

        // Tic-Tac-Toe & Reflex Duel + HUD Banner tests.
        state.ttt_game.player_move(0);
        assert_eq!(state.ttt_game.board[0], Some(true));
        state.set_hud_event(SystemHudEvent {
            kind: HudKind::Wifi,
            title: "Wi-Fi ON".to_string(),
            active: true,
            level_pct: None,
        });
        assert!(state.active_hud_event().is_some());
        state.reaction_game.on_click(Instant::now());
        assert!(matches!(state.reaction_game.phase, ReactionPhase::Waiting(_)));

        // 2D Endless Cat Runner (Koko Run) double-jump & obstacle stepping tests.
        state.runner_game.start();
        assert!(state.runner_game.active);
        assert!(state.runner_game.jump_or_start());
        assert!(state.runner_game.jump_or_start()); // double jump
        assert!(!state.runner_game.jump_or_start()); // capped at 2 jumps while airborne
        for _ in 0..40 {
            let _ = state.runner_game.step(0.025);
        }
        assert!(state.runner_game.distance > 0.0);
        state.runner_game.stop();

        // Interaction frequency & non-repeating SFX cycler + custom skin/theme creator tests.
        state.store.interact_freq = InteractionFreq::Often;
        assert_eq!(state.store.interact_freq.talk_secs(), Some(20));
        state.last_any_sfx_at = None;
        state.last_regular_sfx_at = None;
        state.sfx_stop_at = None;
        let pool = [
            SituationalSfx::SaxChill,
            SituationalSfx::MysterySpy,
            SituationalSfx::Faaah,
        ];
        assert!(state.trigger_cycled_sfx(&pool));
        let first_cue = state.take_audio_cue();
        state.sfx_stop_at = None;
        state.last_any_sfx_at = None;
        state.last_regular_sfx_at = None;
        assert!(state.trigger_cycled_sfx(&pool));
        let second_cue = state.take_audio_cue();
        assert_ne!(first_cue, second_cue);

        state.creator_mode = Some(CreatorKind::Skin);
        state.creator_name = "Sakura Fox".to_string();
        state.creator_shape = CustomSkinShape::BunnyEars;
        state.save_custom_style();
        assert_eq!(state.active_skin_label(), "Sakura Fox");

        state.creator_mode = Some(CreatorKind::Theme);
        state.creator_name = "Mint Glass".to_string();
        state.save_custom_style();
        assert_eq!(state.active_theme_label(), "Mint Glass");

        // Star Catcher: no timer, bouncing stars double on bounce.
        state.mini_game.start();
        assert_eq!(state.mini_game.stars.len(), 1);
        state.mini_game.stars[0].bounce_cd = 0.0;
        state.mini_game.stars[0].x = 0.95;
        state.mini_game.stars[0].vx = 0.8;
        let _ = state.mini_game.step(0.05);
        assert_eq!(state.mini_game.stars.len(), 2);
        state.mini_game.stop();

        // Rich situational reactions across HUD, CPU load, low battery, and Chess outcomes.
        state.set_hud_event(SystemHudEvent {
            kind: HudKind::Wifi,
            title: "Wi-Fi OFF".to_string(),
            active: false,
            level_pct: None,
        });
        assert_eq!(state.pet.mood, Mood::Sad);
        state.active_hud = None;

        let hot_metrics = MetricsSnapshot {
            cpu_pct: 94,
            ..Default::default()
        };
        state.set_metrics(hot_metrics);
        assert_eq!(state.pet.mood, Mood::Angry);

        let low_batt = MetricsSnapshot {
            cpu_pct: 18,
            battery_pct: Some(15),
            ac_online: Some(false),
            ..Default::default()
        };
        state.set_metrics(low_batt);
        assert_eq!(state.pet.mood, Mood::Sleepy);

        state.mode = IslandMode::Expanded;
        state.active_tab = IslandTab::Games;
        state.games_sub_view = GamesSubView::Chess;
        state.on_chess_outcome(ChessOutcome::BlackWins);
        assert_eq!(state.pet.mood, Mood::Excited);

        // Rizz audio gate: triggers Rizz SFX at most sometimes (respecting meme cooldown & parity).
        state.sfx_stop_at = None;
        state.last_any_sfx_at = None;
        state.last_meme_sfx_at = None;
        let _ = state.take_audio_cue();
        assert!(state.trigger_situational_sfx(SituationalSfx::Rizz));
        assert_eq!(
            state.take_audio_cue(),
            Some(AudioCue::Situational(SituationalSfx::Rizz))
        );

        // Too much gaming trigger: after 4 rounds / threshold, queues Overgame SFX + roast speech.
        state.sfx_stop_at = None;
        state.last_any_sfx_at = None;
        state.last_meme_sfx_at = None;
        state.last_overgame_roast_at = None;
        state.game_play_rounds = 3;
        state.maybe_roast_overgaming(Some("Valorant"));
        assert_eq!(
            state.take_audio_cue(),
            Some(AudioCue::Situational(SituationalSfx::Overgame))
        );
        assert!(state.active_speech().is_some_and(|s| s.contains("Valorant")));

        // Games sub-tabs (all 5) & Chess board fit inside expanded layout bounds cleanly.
        state.mode = IslandMode::Expanded;
        state.active_tab = IslandTab::Games;
        state.width.value = state.width.target;
        state.height.value = state.height.target;
        let lay = state.layout();
        assert!(lay.chess_cells[63].bottom <= lay.sub_body.bottom);
        for (idx, expected) in GamesSubView::ALL.iter().enumerate() {
            let r = lay.games_sub_tabs[idx];
            let cx = (r.left + r.right) * 0.5;
            let cy = (r.top + r.bottom) * 0.5;
            let _ = state.on_left_click(cx, cy);
            assert_eq!(state.games_sub_view, *expected);
        }

        // Collapsed media strip exposes a direct Play/Pause toggle without expanding the island.
        state.mode = IslandMode::Collapsed;
        state.store.collapsed_style = CollapsedStyle::Standard;
        state.speech_bubble = None;
        state.active_hud = None;
        state.active_alert = None;
        state.active_notif_toast = None;
        let mut song = MediaSnapshot::default();
        song.title = "Blinding Lights".to_string();
        song.is_playing = true;
        state.set_media(song);
        state.width.value = state.width.target;
        state.height.value = state.height.target;
        let ml = state.layout();
        let px = (ml.collapsed_play_hit.left + ml.collapsed_play_hit.right) * 0.5;
        let py = (ml.collapsed_play_hit.top + ml.collapsed_play_hit.bottom) * 0.5;
        let act = state.on_left_click(px, py);
        assert_eq!(act, UiAction::Media(MediaCommand::TogglePlayPause));
        assert_eq!(state.mode, IslandMode::Collapsed);
        assert!(!state.media.is_playing);

        // Foreground AI app accumulates runtime across heartbeats without crediting idle background AI apps.
        let mut live_ai = HashSet::new();
        live_ai.insert("Codex".to_string());
        live_ai.insert("Antigravity".to_string());
        state.last_screen_tick = Instant::now() - Duration::from_secs(3);
        state.on_heartbeat(
            100,
            now,
            SystemVitals::default(),
            PrivacySnapshot::default(),
            None,
            None,
            None,
            Some("C:\\Program Files\\Antigravity\\Antigravity.exe"),
            live_ai.clone(),
            None,
            None,
        );
        state.last_screen_tick = Instant::now() - Duration::from_secs(4);
        state.on_heartbeat(
            100,
            now,
            SystemVitals::default(),
            PrivacySnapshot::default(),
            None,
            None,
            None,
            Some("C:\\Program Files\\Antigravity\\Antigravity.exe"),
            live_ai,
            None,
            None,
        );
        let ai_rows = state.ai_usage_rows();
        let antigravity_secs = ai_rows
            .iter()
            .find(|r| r.name == "Antigravity")
            .map(|r| r.secs)
            .unwrap_or(0);
        let codex_secs = ai_rows
            .iter()
            .find(|r| r.name == "Codex")
            .map(|r| r.secs)
            .unwrap_or(0);
        assert!(antigravity_secs >= 7);
        assert_eq!(codex_secs, 0);

        // Concurrent AI apps don't double-count wall-clock today secs, and active 1m never shows 0% on 4h budget.
        assert_eq!(state.today_ai_wall_secs(), antigravity_secs);
        state.store.ai_budget_minutes = 240;
        let oc_stats = OpenCodeTodayStats {
            active_secs: 65,
            assistant_turns: 4,
            total_tokens: 15_000,
        };
        state.opencode_today = Some(oc_stats);
        let rows = state.ai_usage_rows();
        let oc_row = rows.iter().find(|r| r.name == "OpenCode").unwrap();
        assert_eq!(oc_row.secs, 65);
        assert_eq!(oc_row.used_pct, 1);
        assert_eq!(oc_row.detail.as_deref(), Some("4t \u{2022} 15K tok"));
        let (_, _, pace_pct) = state.ai_pace_summary();
        assert!(pace_pct >= 1);
    }
}
