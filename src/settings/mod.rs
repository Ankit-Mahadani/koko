//! Configuration model, persistent store (`state.txt`), and 64-line ring-buffer logger.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

const RING_CAPACITY: usize = 64;

/// Fixed-capacity in-memory log ring buffer flushed only when `--log` is enabled.
pub struct RingLogger {
    enabled: bool,
    lines: VecDeque<String>,
}

impl RingLogger {
    /// Creates a ring logger; allocates capacity only when `--log` is enabled.
    pub fn new(enabled: bool) -> Self {
        let cap = if enabled { RING_CAPACITY } else { 0 };
        Self {
            enabled,
            lines: VecDeque::with_capacity(cap),
        }
    }

    /// Pushes a log line into the in-memory ring buffer without touching disk.
    pub fn push(&mut self, msg: &str) {
        if !self.enabled {
            return;
        }
        if self.lines.len() == RING_CAPACITY {
            self.lines.pop_front();
        }
        self.lines.push_back(msg.to_owned());
    }

    /// Flushes buffered lines to `%LOCALAPPDATA%\Koko\koko.log` when `--log` is enabled.
    pub fn flush_to_file(&self) {
        if !self.enabled || self.lines.is_empty() {
            return;
        }
        let Some(path) = koko_data_path("koko.log") else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            for line in &self.lines {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

/// User to-do item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoItem {
    pub done: bool,
    pub text: String,
}

/// Calendar note attached to a specific date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalEvent {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub note: String,
}

/// Pinned favorite app shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShortcut {
    pub name: String,
    pub path: String,
}

/// Today's active screen time entry for a single application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenTimeEntry {
    pub name: String,
    pub secs: u32,
    pub is_ai: bool,
}

/// Collapsed appearance preset for the Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollapsedStyle {
    Standard,
    EyesOnly,
    ThinBar,
}

/// Daily bucketed screen time entry (`YYYY-MM-DD`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyScreenEntry {
    pub date: String,
    pub name: String,
    pub secs: u32,
    pub is_ai: bool,
}

/// Selectable visual skin for Koko.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetSkin {
    Classic,
    Cat,
    Doggu,
    Hamster,
    Cyber,
    Ghost,
}

impl PetSkin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Cat => "Cat",
            Self::Doggu => "Doggu",
            Self::Hamster => "Hamster",
            Self::Cyber => "Cyber",
            Self::Ghost => "Ghost",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Classic => Self::Cat,
            Self::Cat => Self::Doggu,
            Self::Doggu => Self::Hamster,
            Self::Hamster => Self::Cyber,
            Self::Cyber => Self::Ghost,
            Self::Ghost => Self::Classic,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Classic => Self::Ghost,
            Self::Cat => Self::Classic,
            Self::Doggu => Self::Cat,
            Self::Hamster => Self::Doggu,
            Self::Cyber => Self::Hamster,
            Self::Ghost => Self::Cyber,
        }
    }
}

/// Selectable AI backend provider (`Local` default using Qwen3-0.6B GGUF).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    Local,
    Claude,
    ChatGpt,
    Gemini,
    OpenRouter,
    Custom,
}

impl AiProvider {
    pub const ALL: [Self; 6] = [
        Self::Local,
        Self::Claude,
        Self::ChatGpt,
        Self::Gemini,
        Self::OpenRouter,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "Local (GGUF)",
            Self::Claude => "Claude",
            Self::ChatGpt => "ChatGPT",
            Self::Gemini => "Gemini",
            Self::OpenRouter => "OpenRouter",
            Self::Custom => "Custom API",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Claude => "claude",
            Self::ChatGpt => "chatgpt",
            Self::Gemini => "gemini",
            Self::OpenRouter => "openrouter",
            Self::Custom => "custom",
        }
    }

    pub fn from_key(k: &str) -> Self {
        match k {
            "claude" | "anthropic" => Self::Claude,
            "chatgpt" | "openai" => Self::ChatGpt,
            "gemini" | "google" => Self::Gemini,
            "openrouter" => Self::OpenRouter,
            "custom" => Self::Custom,
            _ => Self::Local,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Local => Self::Claude,
            Self::Claude => Self::ChatGpt,
            Self::ChatGpt => Self::Gemini,
            Self::Gemini => Self::OpenRouter,
            Self::OpenRouter => Self::Custom,
            Self::Custom => Self::Local,
        }
    }
}

/// Selectable TTS voice engine (`Windows` default for low RAM, `Kokoro` optional local 82M model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEngine {
    Windows,
    Kokoro,
}

impl VoiceEngine {
    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Kokoro => "Kokoro",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Kokoro => "kokoro",
        }
    }

    pub fn from_key(k: &str) -> Self {
        match k {
            "kokoro" => Self::Kokoro,
            _ => Self::Windows,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Windows => Self::Kokoro,
            Self::Kokoro => Self::Windows,
        }
    }
}

/// How often Koko spontaneously initiates chatter or ambient reactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionFreq {
    Off = 0,
    Rare = 1,
    Balanced = 2,
    Often = 3,
}

impl InteractionFreq {
    pub const ALL: [Self; 4] = [Self::Off, Self::Rare, Self::Balanced, Self::Often];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Rare => "Chill",
            Self::Balanced => "Normal",
            Self::Often => "Chatty",
        }
    }

    pub fn talk_secs(self) -> Option<u64> {
        match self {
            Self::Off => None,
            Self::Rare => Some(180),
            Self::Balanced => Some(50),
            Self::Often => Some(20),
        }
    }

    pub fn regular_sfx_secs(self) -> u64 {
        match self {
            Self::Off => 900,
            Self::Rare => 220,
            Self::Balanced => 135,
            Self::Often => 65,
        }
    }
}

/// Procedural overlay shape for user-created custom pet skins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomSkinShape {
    CatEars = 0,
    BunnyEars = 1,
    CyberVisor = 2,
    HaloAura = 3,
    DogguEars = 4,
    Hamster = 5,
}

impl CustomSkinShape {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::CatEars => "Cat Ears",
            Self::BunnyEars => "Bunny Ears",
            Self::CyberVisor => "Cyber Visor",
            Self::HaloAura => "Halo Aura",
            Self::DogguEars => "Doggu Ears",
            Self::Hamster => "Hamster",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::CatEars => Self::BunnyEars,
            Self::BunnyEars => Self::DogguEars,
            Self::DogguEars => Self::Hamster,
            Self::Hamster => Self::CyberVisor,
            Self::CyberVisor => Self::HaloAura,
            Self::HaloAura => Self::CatEars,
        }
    }
}

/// Curated accent RGB palette for custom skins & themes.
pub const STYLE_PALETTE: [(u8, u8, u8); 8] = [
    (238, 42, 72),   // Crimson Koko
    (56, 189, 248),  // Sky Cyan
    (52, 211, 153),  // Mint Green
    (251, 191, 36),  // Warm Gold
    (167, 139, 250), // Lavender
    (251, 113, 133), // Coral Rose
    (163, 230, 53),  // Neon Lime
    (226, 232, 240), // Ice Pearl
];

/// Curated glass background bases `(name, r, g, b)` for custom themes.
pub const THEME_BG_PALETTE: [(&str, u8, u8, u8); 5] = [
    ("Obsidian", 12, 14, 21),
    ("Slate", 28, 34, 48),
    ("Midnight", 10, 14, 34),
    ("Velvet", 30, 14, 24),
    ("Forest", 11, 26, 20),
];

/// User-added custom Pet Skin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomPetSkin {
    pub name: String,
    pub shape: CustomSkinShape,
    pub color_rgb: (u8, u8, u8),
}

/// User-added custom Glass Theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomThemePreset {
    pub name: String,
    pub bg_rgb: (u8, u8, u8),
    pub accent_rgb: (u8, u8, u8),
}

/// Selectable ambient light glow mode inside the Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmbientStyle {
    Off,
    Reactive,
    Rainbow,
    NeonCyan,
    Sunset,
    Emerald,
    Violet,
    Ice,
}

impl AmbientStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Reactive => "Reactive",
            Self::Rainbow => "Rainbow",
            Self::NeonCyan => "Neon Cyan",
            Self::Sunset => "Sunset",
            Self::Emerald => "Emerald",
            Self::Violet => "Violet",
            Self::Ice => "Ice",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Reactive => "reactive",
            Self::Rainbow => "rainbow",
            Self::NeonCyan => "cyan",
            Self::Sunset => "sunset",
            Self::Emerald => "emerald",
            Self::Violet => "violet",
            Self::Ice => "ice",
        }
    }

    pub fn from_key(k: &str) -> Self {
        match k {
            "off" => Self::Off,
            "rainbow" => Self::Rainbow,
            "cyan" | "neoncyan" => Self::NeonCyan,
            "sunset" => Self::Sunset,
            "emerald" => Self::Emerald,
            "violet" => Self::Violet,
            "ice" => Self::Ice,
            _ => Self::Reactive,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Reactive,
            Self::Reactive => Self::Rainbow,
            Self::Rainbow => Self::NeonCyan,
            Self::NeonCyan => Self::Sunset,
            Self::Sunset => Self::Emerald,
            Self::Emerald => Self::Violet,
            Self::Violet => Self::Ice,
            Self::Ice => Self::Off,
        }
    }
}

/// Selectable color theme preset for the Dynamic Island pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    Obsidian,
    Frosted,
    Neon,
    Rose,
    Glassmorphism,
    Violet,
    Emerald,
}

impl ThemePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Frosted => "Frosted",
            Self::Neon => "Neon",
            Self::Rose => "Rose",
            Self::Glassmorphism => "Glass",
            Self::Violet => "Violet",
            Self::Emerald => "Emerald",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Obsidian => Self::Frosted,
            Self::Frosted => Self::Neon,
            Self::Neon => Self::Rose,
            Self::Rose => Self::Glassmorphism,
            Self::Glassmorphism => Self::Violet,
            Self::Violet => Self::Emerald,
            Self::Emerald => Self::Obsidian,
        }
    }
}

/// Single persisted local leaderboard record across Koko mini-games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderboardEntry {
    pub game: String,
    pub score: u32,
    pub date: String,
}

/// Persistent user state stored in `%LOCALAPPDATA%\Koko\state.txt`.
#[derive(Debug, Clone)]
pub struct KokoStore {
    pub window_pos: Option<(i32, i32)>,
    pub user_name: Option<String>,
    pub clerk_user_id: Option<String>,
    pub clerk_email: Option<String>,
    pub clerk_name: Option<String>,
    pub is_locked: bool,
    pub collapsed_style: CollapsedStyle,
    pub pet_skin: PetSkin,
    pub theme_preset: ThemePreset,
    pub custom_skins: Vec<CustomPetSkin>,
    pub active_custom_skin: Option<usize>,
    pub custom_themes: Vec<CustomThemePreset>,
    pub active_custom_theme: Option<usize>,
    pub interact_freq: InteractionFreq,
    pub ambient_light_enabled: bool,
    pub ambient_style: AmbientStyle,
    pub toggle_hotkey: String,
    pub game_overlay_enabled: bool,
    pub koko_talk_enabled: bool,
    pub sound_fx_enabled: bool,
    pub voice_tts_enabled: bool,
    pub voice_engine: VoiceEngine,
    pub ai_provider: AiProvider,
    pub local_model_id: String,
    pub custom_gguf_url: String,
    pub api_key_claude: String,
    pub api_key_openai: String,
    pub api_key_gemini: String,
    pub api_key_openrouter: String,
    pub api_key_custom: String,
    pub ai_model_claude: String,
    pub ai_model_openai: String,
    pub ai_model_gemini: String,
    pub ai_model_openrouter: String,
    pub ai_model_custom: String,
    pub ai_endpoint_custom: String,
    pub pet_energy: u8,
    pub game_best: u32,
    pub runner_best: u32,
    pub snake_best: u32,
    pub g2048_best: u32,
    pub chess_wins: u32,
    pub ttt_wins: u32,
    pub reflex_best_ms: u32,
    pub leaderboard: Vec<LeaderboardEntry>,
    pub watched_repo: String,
    pub ai_streak_days: u32,
    pub last_ai_date: String,
    pub ai_wall_date: String,
    pub ai_wall_secs: u32,
    pub recent_capture_enabled: bool,
    pub focus_minutes: u32,
    pub focus_streak_days: u32,
    pub last_focus_date: String,
    pub focus_sessions_today: u32,
    pub metrics_enabled: [bool; 6],
    pub stats_in_pill: bool,
    pub alerts_enabled: bool,
    pub weather_enabled: bool,
    pub weather_in_pill: bool,
    pub weather_city: String,
    pub ai_budget_minutes: u32,
    pub notif_popup_enabled: bool,
    pub clipboard_capture_enabled: bool,
    pub run_at_startup: bool,
    pub screen_daily: Vec<DailyScreenEntry>,
    pub screen_older: Vec<ScreenTimeEntry>,
    pub todos: Vec<TodoItem>,
    pub cal_events: Vec<CalEvent>,
    pub fav_apps: Vec<AppShortcut>,
    pub shelf_paths: Vec<String>,
    pub recent_apps: Vec<AppShortcut>,
}

impl Default for KokoStore {
    fn default() -> Self {
        Self {
            window_pos: None,
            user_name: None,
            clerk_user_id: None,
            clerk_email: None,
            clerk_name: None,
            is_locked: false,
            collapsed_style: CollapsedStyle::Standard,
            pet_skin: PetSkin::Classic,
            theme_preset: ThemePreset::Obsidian,
            custom_skins: Vec::new(),
            active_custom_skin: None,
            custom_themes: Vec::new(),
            active_custom_theme: None,
            interact_freq: InteractionFreq::Balanced,
            ambient_light_enabled: true,
            ambient_style: AmbientStyle::Reactive,
            toggle_hotkey: "Alt+K".to_string(),
            game_overlay_enabled: true,
            koko_talk_enabled: true,
            sound_fx_enabled: true,
            voice_tts_enabled: true,
            voice_engine: VoiceEngine::Windows,
            ai_provider: AiProvider::Local,
            local_model_id: "qwen3-0.6b".to_string(),
            custom_gguf_url: String::new(),
            api_key_claude: String::new(),
            api_key_openai: String::new(),
            api_key_gemini: String::new(),
            api_key_openrouter: String::new(),
            api_key_custom: String::new(),
            ai_model_claude: "claude-sonnet-4-20250514".to_string(),
            ai_model_openai: "gpt-4o-mini".to_string(),
            ai_model_gemini: "gemini-2.0-flash".to_string(),
            ai_model_openrouter: "openai/gpt-4o-mini".to_string(),
            ai_model_custom: String::new(),
            ai_endpoint_custom: String::new(),
            pet_energy: 85,
            game_best: 0,
            runner_best: 0,
            snake_best: 0,
            g2048_best: 0,
            chess_wins: 0,
            ttt_wins: 0,
            reflex_best_ms: 0,
            leaderboard: Vec::new(),
            watched_repo: String::new(),
            ai_streak_days: 0,
            last_ai_date: String::new(),
            ai_wall_date: String::new(),
            ai_wall_secs: 0,
            recent_capture_enabled: false,
            focus_minutes: 25,
            focus_streak_days: 0,
            last_focus_date: String::new(),
            focus_sessions_today: 0,
            metrics_enabled: [true, true, true, true, true, true],
            stats_in_pill: true,
            alerts_enabled: true,
            weather_enabled: true,
            weather_in_pill: false,
            weather_city: String::new(),
            ai_budget_minutes: 120,
            notif_popup_enabled: true,
            clipboard_capture_enabled: true,
            run_at_startup: true,
            screen_daily: Vec::new(),
            screen_older: Vec::new(),
            todos: vec![
                TodoItem {
                    done: false,
                    text: "Try dragging Koko anywhere".to_string(),
                },
                TodoItem {
                    done: false,
                    text: "Start a 25m Focus session".to_string(),
                },
            ],
            cal_events: Vec::new(),
            fav_apps: default_fav_apps(),
            shelf_paths: Vec::new(),
            recent_apps: Vec::new(),
        }
    }
}

impl KokoStore {
    /// Loads persisted state from `%LOCALAPPDATA%\Koko\state.txt`, or defaults on first run.
    pub fn load() -> Self {
        let Some(path) = koko_data_path("state.txt") else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::from_storage_str(&raw)
    }

    /// Parses persisted state from a serialized `state.txt` string.
    pub fn from_storage_str(raw: &str) -> Self {
        let mut store = Self {
            window_pos: None,
            user_name: None,
            clerk_user_id: None,
            clerk_email: None,
            clerk_name: None,
            is_locked: false,
            collapsed_style: CollapsedStyle::Standard,
            pet_skin: PetSkin::Classic,
            theme_preset: ThemePreset::Obsidian,
            custom_skins: Vec::new(),
            active_custom_skin: None,
            custom_themes: Vec::new(),
            active_custom_theme: None,
            interact_freq: InteractionFreq::Balanced,
            ambient_light_enabled: true,
            ambient_style: AmbientStyle::Reactive,
            toggle_hotkey: "Alt+K".to_string(),
            game_overlay_enabled: true,
            koko_talk_enabled: true,
            sound_fx_enabled: true,
            voice_tts_enabled: true,
            voice_engine: VoiceEngine::Windows,
            ai_provider: AiProvider::Local,
            local_model_id: "qwen3-0.6b".to_string(),
            custom_gguf_url: String::new(),
            api_key_claude: String::new(),
            api_key_openai: String::new(),
            api_key_gemini: String::new(),
            api_key_openrouter: String::new(),
            api_key_custom: String::new(),
            ai_model_claude: "claude-sonnet-4-20250514".to_string(),
            ai_model_openai: "gpt-4o-mini".to_string(),
            ai_model_gemini: "gemini-2.0-flash".to_string(),
            ai_model_openrouter: "openai/gpt-4o-mini".to_string(),
            ai_model_custom: String::new(),
            ai_endpoint_custom: String::new(),
            pet_energy: 85,
            game_best: 0,
            runner_best: 0,
            snake_best: 0,
            g2048_best: 0,
            chess_wins: 0,
            ttt_wins: 0,
            reflex_best_ms: 0,
            leaderboard: Vec::new(),
            watched_repo: String::new(),
            ai_streak_days: 0,
            last_ai_date: String::new(),
            ai_wall_date: String::new(),
            ai_wall_secs: 0,
            recent_capture_enabled: false,
            focus_minutes: 25,
            focus_streak_days: 0,
            last_focus_date: String::new(),
            focus_sessions_today: 0,
            metrics_enabled: [true, true, true, true, true, true],
            stats_in_pill: true,
            alerts_enabled: true,
            weather_enabled: true,
            weather_in_pill: false,
            weather_city: String::new(),
            ai_budget_minutes: 120,
            notif_popup_enabled: true,
            clipboard_capture_enabled: true,
            run_at_startup: true,
            screen_daily: Vec::new(),
            screen_older: Vec::new(),
            todos: Vec::new(),
            cal_events: Vec::new(),
            fav_apps: Vec::new(),
            shelf_paths: Vec::new(),
            recent_apps: Vec::new(),
        };
        let mut legacy_date = String::new();
        let mut legacy_entries: Vec<ScreenTimeEntry> = Vec::new();

        for line in raw.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.first().copied() {
                Some("POS") if parts.len() >= 3 => {
                    if let (Ok(x), Ok(y)) = (parts[1].parse::<i32>(), parts[2].parse::<i32>()) {
                        store.window_pos = Some((x, y));
                    }
                }
                Some("USER_NAME") if parts.len() >= 2 => {
                    let name = unescape_field(parts[1]);
                    if !name.is_empty() {
                        store.user_name = Some(name);
                    }
                }
                Some("ACCOUNT") if parts.len() >= 4 => {
                    let uid = unescape_field(parts[1]);
                    let email = unescape_field(parts[2]);
                    let name = unescape_field(parts[3]);
                    if !uid.is_empty() || !email.is_empty() {
                        store.clerk_user_id = if uid.is_empty() { None } else { Some(uid) };
                        store.clerk_email = if email.is_empty() { None } else { Some(email) };
                        store.clerk_name = if name.is_empty() { None } else { Some(name) };
                    }
                }
                Some("SKIN") if parts.len() >= 2 => {
                    store.pet_skin = match parts[1] {
                        "cat" => PetSkin::Cat,
                        "doggu" => PetSkin::Doggu,
                        "hamster" => PetSkin::Hamster,
                        "cyber" => PetSkin::Cyber,
                        "ghost" => PetSkin::Ghost,
                        _ => PetSkin::Classic,
                    };
                }
                Some("THEME") if parts.len() >= 2 => {
                    store.theme_preset = match parts[1] {
                        "frosted" => ThemePreset::Frosted,
                        "neon" => ThemePreset::Neon,
                        "rose" => ThemePreset::Rose,
                        "glass" | "glassmorphism" => ThemePreset::Glassmorphism,
                        "violet" => ThemePreset::Violet,
                        "emerald" => ThemePreset::Emerald,
                        _ => ThemePreset::Obsidian,
                    };
                }
                Some("KOKO_TALK") if parts.len() >= 2 => {
                    store.koko_talk_enabled = parts[1] == "1";
                }
                Some("INTERACT_FREQ") if parts.len() >= 2 => {
                    store.interact_freq = match parts[1] {
                        "off" => InteractionFreq::Off,
                        "rare" => InteractionFreq::Rare,
                        "often" => InteractionFreq::Often,
                        _ => InteractionFreq::Balanced,
                    };
                }
                Some("CSKIN") if parts.len() >= 6 => {
                    let name = unescape_field(parts[1]);
                    let shape = match parts[2] {
                        "bunny" => CustomSkinShape::BunnyEars,
                        "doggu" => CustomSkinShape::DogguEars,
                        "hamster" => CustomSkinShape::Hamster,
                        "visor" => CustomSkinShape::CyberVisor,
                        "halo" => CustomSkinShape::HaloAura,
                        _ => CustomSkinShape::CatEars,
                    };
                    if !name.is_empty() {
                        store.custom_skins.push(CustomPetSkin {
                            name,
                            shape,
                            color_rgb: (
                                parts[3].parse::<u8>().unwrap_or(238),
                                parts[4].parse::<u8>().unwrap_or(42),
                                parts[5].parse::<u8>().unwrap_or(72),
                            ),
                        });
                    }
                }
                Some("ACTIVE_CSKIN") if parts.len() >= 2 => {
                    store.active_custom_skin = parts[1].parse::<usize>().ok();
                }
                Some("CTHEME") if parts.len() >= 8 => {
                    let name = unescape_field(parts[1]);
                    if !name.is_empty() {
                        store.custom_themes.push(CustomThemePreset {
                            name,
                            bg_rgb: (
                                parts[2].parse::<u8>().unwrap_or(12),
                                parts[3].parse::<u8>().unwrap_or(14),
                                parts[4].parse::<u8>().unwrap_or(21),
                            ),
                            accent_rgb: (
                                parts[5].parse::<u8>().unwrap_or(238),
                                parts[6].parse::<u8>().unwrap_or(42),
                                parts[7].parse::<u8>().unwrap_or(72),
                            ),
                        });
                    }
                }
                Some("ACTIVE_CTHEME") if parts.len() >= 2 => {
                    store.active_custom_theme = parts[1].parse::<usize>().ok();
                }
                Some("SOUND_FX") if parts.len() >= 3 => {
                    store.sound_fx_enabled = parts[1] == "1";
                    store.voice_tts_enabled = parts[2] == "1";
                }
                Some("VOICE_ENGINE") if parts.len() >= 2 => {
                    store.voice_engine = VoiceEngine::from_key(parts[1]);
                }
                Some("AI_PROVIDER") if parts.len() >= 2 => {
                    store.ai_provider = AiProvider::from_key(parts[1]);
                }
                Some("AI_LOCAL_MODEL") if parts.len() >= 2 => {
                    let id = unescape_field(parts[1]);
                    if !id.is_empty() {
                        store.local_model_id = id;
                    }
                }
                Some("AI_CUSTOM_GGUF") if parts.len() >= 2 => {
                    store.custom_gguf_url = unescape_field(parts[1]);
                }
                Some("AI_KEY") if parts.len() >= 3 => {
                    let val = unescape_field(parts[2]);
                    match parts[1] {
                        "claude" => store.api_key_claude = val,
                        "chatgpt" | "openai" => store.api_key_openai = val,
                        "gemini" => store.api_key_gemini = val,
                        "openrouter" => store.api_key_openrouter = val,
                        "custom" => store.api_key_custom = val,
                        _ => {}
                    }
                }
                Some("AI_MODEL") if parts.len() >= 3 => {
                    let val = unescape_field(parts[2]);
                    match parts[1] {
                        "claude" => {
                            if !val.is_empty() {
                                store.ai_model_claude = val;
                            }
                        }
                        "chatgpt" | "openai" => {
                            if !val.is_empty() {
                                store.ai_model_openai = val;
                            }
                        }
                        "gemini" => {
                            if !val.is_empty() {
                                store.ai_model_gemini = val;
                            }
                        }
                        "openrouter" => {
                            if !val.is_empty() {
                                store.ai_model_openrouter = val;
                            }
                        }
                        "custom" => store.ai_model_custom = val,
                        _ => {}
                    }
                }
                Some("AI_ENDPOINT") if parts.len() >= 2 => {
                    store.ai_endpoint_custom = unescape_field(parts[1]);
                }
                Some("PET_CARE") if parts.len() >= 3 => {
                    store.pet_energy = parts[1].parse::<u8>().unwrap_or(85).min(100);
                    store.game_best = parts[2].parse::<u32>().unwrap_or(0);
                }
                Some("RUNNER_BEST") if parts.len() >= 2 => {
                    store.runner_best = parts[1].parse::<u32>().unwrap_or(0);
                }
                Some("GAME_STATS") if parts.len() >= 6 => {
                    store.snake_best = parts[1].parse::<u32>().unwrap_or(0);
                    store.g2048_best = parts[2].parse::<u32>().unwrap_or(0);
                    store.chess_wins = parts[3].parse::<u32>().unwrap_or(0);
                    store.ttt_wins = parts[4].parse::<u32>().unwrap_or(0);
                    store.reflex_best_ms = parts[5].parse::<u32>().unwrap_or(0);
                }
                Some("LB_ROW") if parts.len() >= 4 => {
                    if let Ok(score) = parts[2].parse::<u32>() {
                        store.leaderboard.push(LeaderboardEntry {
                            game: unescape_field(parts[1]),
                            score,
                            date: unescape_field(parts[3]),
                        });
                    }
                }
                Some("WATCH_REPO") if parts.len() >= 2 => {
                    store.watched_repo = unescape_field(parts[1]);
                }
                Some("AI_STREAK") if parts.len() >= 3 => {
                    store.ai_streak_days = parts[1].parse::<u32>().unwrap_or(0);
                    store.last_ai_date = unescape_field(parts[2]);
                }
                Some("AI_WALL") if parts.len() >= 3 => {
                    store.ai_wall_date = unescape_field(parts[1]);
                    store.ai_wall_secs = parts[2].parse::<u32>().unwrap_or(0);
                }
                Some("FOCUS_STREAK") if parts.len() >= 4 => {
                    store.focus_streak_days = parts[1].parse::<u32>().unwrap_or(0);
                    store.last_focus_date = unescape_field(parts[2]);
                    store.focus_sessions_today = parts[3].parse::<u32>().unwrap_or(0);
                }
                Some("ALERTS") if parts.len() >= 2 => {
                    store.alerts_enabled = parts[1] == "1";
                }
                Some("LOCK") if parts.len() >= 2 => {
                    store.is_locked = parts[1] == "1";
                }
                Some("STYLE") if parts.len() >= 2 => {
                    store.collapsed_style = match parts[1] {
                        "eyes" => CollapsedStyle::EyesOnly,
                        "thin" => CollapsedStyle::ThinBar,
                        _ => CollapsedStyle::Standard,
                    };
                }
                Some("AMBIENT") if parts.len() >= 2 => {
                    store.ambient_light_enabled = parts[1] == "1";
                    if !store.ambient_light_enabled {
                        store.ambient_style = AmbientStyle::Off;
                    }
                }
                Some("AMB_STYLE") if parts.len() >= 2 => {
                    store.ambient_style = AmbientStyle::from_key(parts[1]);
                    store.ambient_light_enabled = store.ambient_style != AmbientStyle::Off;
                }
                Some("HOTKEY") if parts.len() >= 2 => {
                    let hk = unescape_field(parts[1]);
                    if !hk.trim().is_empty() {
                        store.toggle_hotkey = hk;
                    }
                }
                Some("GAME_OVERLAY") if parts.len() >= 2 => {
                    store.game_overlay_enabled = parts[1] == "1";
                }
                Some("RECENT_OPT_IN") if parts.len() >= 2 => {
                    store.recent_capture_enabled = parts[1] == "1";
                }
                Some("FOCUS_MIN") if parts.len() >= 2 => {
                    if let Ok(m) = parts[1].parse::<u32>() {
                        store.focus_minutes = m.clamp(5, 120);
                    }
                }
                Some("METRICS") if parts.len() >= 6 => {
                    let count = parts.len().saturating_sub(1).min(6);
                    for i in 0..count {
                        store.metrics_enabled[i] = parts[i + 1] == "1";
                    }
                }
                Some("STATS_PILL") if parts.len() >= 2 => {
                    store.stats_in_pill = parts[1] == "1";
                }
                Some("WEATHER") if parts.len() >= 4 => {
                    store.weather_enabled = parts[1] == "1";
                    store.weather_in_pill = parts[2] == "1";
                    store.weather_city = unescape_field(parts[3]);
                }
                Some("AI_BUDGET") if parts.len() >= 2 => {
                    if let Ok(m) = parts[1].parse::<u32>() {
                        store.ai_budget_minutes = m.clamp(30, 480);
                    }
                }
                Some("NOTIF_POPUP") if parts.len() >= 2 => {
                    store.notif_popup_enabled = parts[1] == "1";
                }
                Some("SCR_DATE") if parts.len() >= 2 => {
                    legacy_date = unescape_field(parts[1]);
                }
                Some("SCR") if parts.len() >= 4 => {
                    let name = unescape_field(parts[1]);
                    if let Ok(secs) = parts[2].parse::<u32>() {
                        let is_ai = parts[3] == "1";
                        if !name.is_empty() && secs > 0 {
                            legacy_entries.push(ScreenTimeEntry { name, secs, is_ai });
                        }
                    }
                }
                Some("SCRD") if parts.len() >= 5 => {
                    let date = unescape_field(parts[1]);
                    let name = unescape_field(parts[2]);
                    if let Ok(secs) = parts[3].parse::<u32>() {
                        let is_ai = parts[4] == "1";
                        if !date.is_empty() && !name.is_empty() && secs > 0 {
                            store.screen_daily.push(DailyScreenEntry {
                                date,
                                name,
                                secs,
                                is_ai,
                            });
                        }
                    }
                }
                Some("SCR_OLD") if parts.len() >= 4 => {
                    let name = unescape_field(parts[1]);
                    if let Ok(secs) = parts[2].parse::<u32>() {
                        let is_ai = parts[3] == "1";
                        if !name.is_empty() && secs > 0 {
                            store.screen_older.push(ScreenTimeEntry { name, secs, is_ai });
                        }
                    }
                }
                Some("TODO") if parts.len() >= 3 => {
                    let done = parts[1] == "1";
                    let text = unescape_field(parts[2]);
                    if !text.is_empty() {
                        store.todos.push(TodoItem { done, text });
                    }
                }
                Some("CAL") if parts.len() >= 5 => {
                    if let (Ok(y), Ok(m), Ok(d)) = (
                        parts[1].parse::<i32>(),
                        parts[2].parse::<u8>(),
                        parts[3].parse::<u8>(),
                    ) {
                        let note = unescape_field(parts[4]);
                        if !note.is_empty() {
                            store.cal_events.push(CalEvent {
                                year: y,
                                month: m,
                                day: d,
                                note,
                            });
                        }
                    }
                }
                Some("APP") if parts.len() >= 3 => {
                    let name = unescape_field(parts[1]);
                    let path = unescape_field(parts[2]);
                    if !name.is_empty() && !path.is_empty() {
                        store.fav_apps.push(AppShortcut { name, path });
                    }
                }
                Some("CLIP_CAP") if parts.len() >= 2 => {
                    store.clipboard_capture_enabled = parts[1] == "1";
                }
                Some("STARTUP") if parts.len() >= 2 => {
                    store.run_at_startup = parts[1] == "1";
                }
                Some("SHELF") if parts.len() >= 2 => {
                    let path = unescape_field(parts[1]);
                    if !path.is_empty() && store.shelf_paths.len() < 16 {
                        store.shelf_paths.push(path);
                    }
                }
                Some("RECENT_APP") if parts.len() >= 3 => {
                    let name = unescape_field(parts[1]);
                    let path = unescape_field(parts[2]);
                    if !name.is_empty() && !path.is_empty() && store.recent_apps.len() < 8 {
                        store.recent_apps.push(AppShortcut { name, path });
                    }
                }
                _ => {}
            }
        }

        if !legacy_date.is_empty() && !legacy_entries.is_empty() {
            for entry in legacy_entries {
                store.screen_daily.push(DailyScreenEntry {
                    date: legacy_date.clone(),
                    name: entry.name,
                    secs: entry.secs,
                    is_ai: entry.is_ai,
                });
            }
        }
        if store.fav_apps.is_empty() {
            store.fav_apps = default_fav_apps();
        }
        if store.active_custom_skin.is_some_and(|i| i >= store.custom_skins.len()) {
            store.active_custom_skin = None;
        }
        if store.active_custom_theme.is_some_and(|i| i >= store.custom_themes.len()) {
            store.active_custom_theme = None;
        }
        store
    }

    /// Rolls daily entries older than 35 days into `screen_older` so file size stays bounded.
    pub fn compact_screen_history(&mut self, today_days: i32) {
        let mut kept = Vec::with_capacity(self.screen_daily.len());
        for entry in self.screen_daily.drain(..) {
            let keep = parse_ymd_days(&entry.date)
                .map(|d| today_days - d <= 35)
                .unwrap_or(true);
            if keep {
                kept.push(entry);
            } else if let Some(existing) = self
                .screen_older
                .iter_mut()
                .find(|e| e.name.eq_ignore_ascii_case(&entry.name))
            {
                existing.secs = existing.secs.saturating_add(entry.secs);
                existing.is_ai |= entry.is_ai;
            } else {
                self.screen_older.push(ScreenTimeEntry {
                    name: entry.name,
                    secs: entry.secs,
                    is_ai: entry.is_ai,
                });
            }
        }
        self.screen_daily = kept;
    }

    /// Records a ranked score run onto the local leaderboard (keeps top 12 highest scores).
    pub fn record_leaderboard(&mut self, game: &str, score: u32, date: &str) {
        if score == 0 {
            return;
        }
        self.leaderboard.push(LeaderboardEntry {
            game: game.to_string(),
            score,
            date: date.to_string(),
        });
        self.leaderboard.sort_by_key(|a| std::cmp::Reverse(a.score));
        if self.leaderboard.len() > 12 {
            self.leaderboard.truncate(12);
        }
    }

    /// Serializes store fields into tab-delimited `state.txt` lines.
    pub fn to_storage_string(&self) -> String {
        let mut out = String::new();
        if let Some((x, y)) = self.window_pos {
            out.push_str(&format!("POS\t{x}\t{y}\n"));
        }
        if let Some(name) = &self.user_name {
            out.push_str(&format!("USER_NAME\t{}\n", escape_field(name)));
        }
        if self.clerk_user_id.is_some() || self.clerk_email.is_some() {
            out.push_str(&format!(
                "ACCOUNT\t{}\t{}\t{}\n",
                escape_field(self.clerk_user_id.as_deref().unwrap_or("")),
                escape_field(self.clerk_email.as_deref().unwrap_or("")),
                escape_field(self.clerk_name.as_deref().unwrap_or("")),
            ));
        }
        out.push_str(&format!("LOCK\t{}\n", b01(self.is_locked)));
        out.push_str(&format!(
            "STYLE\t{}\n",
            match self.collapsed_style {
                CollapsedStyle::Standard => "std",
                CollapsedStyle::EyesOnly => "eyes",
                CollapsedStyle::ThinBar => "thin",
            }
        ));
        out.push_str(&format!(
            "SKIN\t{}\n",
            match self.pet_skin {
                PetSkin::Classic => "classic",
                PetSkin::Cat => "cat",
                PetSkin::Doggu => "doggu",
                PetSkin::Hamster => "hamster",
                PetSkin::Cyber => "cyber",
                PetSkin::Ghost => "ghost",
            }
        ));
        out.push_str(&format!(
            "THEME\t{}\n",
            match self.theme_preset {
                ThemePreset::Obsidian => "obsidian",
                ThemePreset::Frosted => "frosted",
                ThemePreset::Neon => "neon",
                ThemePreset::Rose => "rose",
                ThemePreset::Glassmorphism => "glass",
                ThemePreset::Violet => "violet",
                ThemePreset::Emerald => "emerald",
            }
        ));
        out.push_str(&format!("AMBIENT\t{}\n", b01(self.ambient_light_enabled)));
        out.push_str(&format!("AMB_STYLE\t{}\n", self.ambient_style.key()));
        out.push_str(&format!("HOTKEY\t{}\n", escape_field(&self.toggle_hotkey)));
        out.push_str(&format!("GAME_OVERLAY\t{}\n", b01(self.game_overlay_enabled)));
        out.push_str(&format!("KOKO_TALK\t{}\n", b01(self.koko_talk_enabled)));
        out.push_str(&format!(
            "INTERACT_FREQ\t{}\n",
            match self.interact_freq {
                InteractionFreq::Off => "off",
                InteractionFreq::Rare => "rare",
                InteractionFreq::Balanced => "balanced",
                InteractionFreq::Often => "often",
            }
        ));
        for sk in &self.custom_skins {
            out.push_str(&format!(
                "CSKIN\t{}\t{}\t{}\t{}\t{}\n",
                escape_field(&sk.name),
                match sk.shape {
                    CustomSkinShape::CatEars => "cat",
                    CustomSkinShape::BunnyEars => "bunny",
                    CustomSkinShape::DogguEars => "doggu",
                    CustomSkinShape::Hamster => "hamster",
                    CustomSkinShape::CyberVisor => "visor",
                    CustomSkinShape::HaloAura => "halo",
                },
                sk.color_rgb.0,
                sk.color_rgb.1,
                sk.color_rgb.2
            ));
        }
        if let Some(idx) = self.active_custom_skin {
            out.push_str(&format!("ACTIVE_CSKIN\t{idx}\n"));
        }
        for th in &self.custom_themes {
            out.push_str(&format!(
                "CTHEME\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                escape_field(&th.name),
                th.bg_rgb.0,
                th.bg_rgb.1,
                th.bg_rgb.2,
                th.accent_rgb.0,
                th.accent_rgb.1,
                th.accent_rgb.2
            ));
        }
        if let Some(idx) = self.active_custom_theme {
            out.push_str(&format!("ACTIVE_CTHEME\t{idx}\n"));
        }
        out.push_str(&format!(
            "SOUND_FX\t{}\t{}\n",
            b01(self.sound_fx_enabled),
            b01(self.voice_tts_enabled)
        ));
        out.push_str(&format!("VOICE_ENGINE\t{}\n", self.voice_engine.key()));
        out.push_str(&format!("AI_PROVIDER\t{}\n", self.ai_provider.key()));
        out.push_str(&format!(
            "AI_LOCAL_MODEL\t{}\n",
            escape_field(&self.local_model_id)
        ));
        if !self.custom_gguf_url.is_empty() {
            out.push_str(&format!(
                "AI_CUSTOM_GGUF\t{}\n",
                escape_field(&self.custom_gguf_url)
            ));
        }
        for (k, v) in [
            ("claude", &self.api_key_claude),
            ("chatgpt", &self.api_key_openai),
            ("gemini", &self.api_key_gemini),
            ("openrouter", &self.api_key_openrouter),
            ("custom", &self.api_key_custom),
        ] {
            if !v.is_empty() {
                out.push_str(&format!("AI_KEY\t{k}\t{}\n", escape_field(v)));
            }
        }
        for (k, v) in [
            ("claude", &self.ai_model_claude),
            ("chatgpt", &self.ai_model_openai),
            ("gemini", &self.ai_model_gemini),
            ("openrouter", &self.ai_model_openrouter),
            ("custom", &self.ai_model_custom),
        ] {
            if !v.is_empty() {
                out.push_str(&format!("AI_MODEL\t{k}\t{}\n", escape_field(v)));
            }
        }
        if !self.ai_endpoint_custom.is_empty() {
            out.push_str(&format!(
                "AI_ENDPOINT\t{}\n",
                escape_field(&self.ai_endpoint_custom)
            ));
        }
        out.push_str(&format!("PET_CARE\t{}\t{}\n", self.pet_energy, self.game_best));
        out.push_str(&format!("RUNNER_BEST\t{}\n", self.runner_best));
        out.push_str(&format!(
            "GAME_STATS\t{}\t{}\t{}\t{}\t{}\n",
            self.snake_best, self.g2048_best, self.chess_wins, self.ttt_wins, self.reflex_best_ms
        ));
        for row in self.leaderboard.iter().take(12) {
            out.push_str(&format!(
                "LB_ROW\t{}\t{}\t{}\n",
                escape_field(&row.game),
                row.score,
                escape_field(&row.date)
            ));
        }
        if !self.watched_repo.is_empty() {
            out.push_str(&format!("WATCH_REPO\t{}\n", escape_field(&self.watched_repo)));
        }
        out.push_str(&format!(
            "AI_STREAK\t{}\t{}\n",
            self.ai_streak_days,
            escape_field(&self.last_ai_date)
        ));
        if !self.ai_wall_date.is_empty() && self.ai_wall_secs > 0 {
            out.push_str(&format!(
                "AI_WALL\t{}\t{}\n",
                escape_field(&self.ai_wall_date),
                self.ai_wall_secs
            ));
        }
        out.push_str(&format!(
            "RECENT_OPT_IN\t{}\n",
            if self.recent_capture_enabled { "1" } else { "0" }
        ));
        out.push_str(&format!("FOCUS_MIN\t{}\n", self.focus_minutes));
        out.push_str(&format!(
            "FOCUS_STREAK\t{}\t{}\t{}\n",
            self.focus_streak_days,
            escape_field(&self.last_focus_date),
            self.focus_sessions_today
        ));
        out.push_str(&format!(
            "METRICS\t{}\t{}\t{}\t{}\t{}\t{}\n",
            b01(self.metrics_enabled[0]),
            b01(self.metrics_enabled[1]),
            b01(self.metrics_enabled[2]),
            b01(self.metrics_enabled[3]),
            b01(self.metrics_enabled[4]),
            b01(self.metrics_enabled[5]),
        ));
        out.push_str(&format!("STATS_PILL\t{}\n", b01(self.stats_in_pill)));
        out.push_str(&format!("ALERTS\t{}\n", b01(self.alerts_enabled)));
        out.push_str(&format!(
            "WEATHER\t{}\t{}\t{}\n",
            b01(self.weather_enabled),
            b01(self.weather_in_pill),
            escape_field(&self.weather_city)
        ));
        out.push_str(&format!("AI_BUDGET\t{}\n", self.ai_budget_minutes));
        out.push_str(&format!("NOTIF_POPUP\t{}\n", b01(self.notif_popup_enabled)));
        for s in &self.screen_daily {
            out.push_str(&format!(
                "SCRD\t{}\t{}\t{}\t{}\n",
                escape_field(&s.date),
                escape_field(&s.name),
                s.secs,
                b01(s.is_ai)
            ));
        }
        for s in &self.screen_older {
            out.push_str(&format!(
                "SCR_OLD\t{}\t{}\t{}\n",
                escape_field(&s.name),
                s.secs,
                b01(s.is_ai)
            ));
        }

        for todo in &self.todos {
            out.push_str(&format!(
                "TODO\t{}\t{}\n",
                if todo.done { "1" } else { "0" },
                escape_field(&todo.text)
            ));
        }
        for ev in &self.cal_events {
            out.push_str(&format!(
                "CAL\t{}\t{}\t{}\t{}\n",
                ev.year,
                ev.month,
                ev.day,
                escape_field(&ev.note)
            ));
        }
        for app in &self.fav_apps {
            out.push_str(&format!(
                "APP\t{}\t{}\n",
                escape_field(&app.name),
                escape_field(&app.path)
            ));
        }
        out.push_str(&format!(
            "CLIP_CAP\t{}\n",
            b01(self.clipboard_capture_enabled)
        ));
        out.push_str(&format!("STARTUP\t{}\n", b01(self.run_at_startup)));
        for path in &self.shelf_paths {
            out.push_str(&format!("SHELF\t{}\n", escape_field(path)));
        }
        if self.recent_capture_enabled {
            for app in &self.recent_apps {
                out.push_str(&format!(
                    "RECENT_APP\t{}\t{}\n",
                    escape_field(&app.name),
                    escape_field(&app.path)
                ));
            }
        }
        out
    }

    /// Saves persisted state atomically to `%LOCALAPPDATA%\Koko\state.txt` on the local PC.
    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        let Some(path) = koko_data_path("state.txt") else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let out = self.to_storage_string();
        let tmp_path = path.with_extension("txt.tmp");
        if fs::write(&tmp_path, &out).is_ok() {
            if fs::rename(&tmp_path, &path).is_err() {
                let _ = fs::write(&path, out);
                let _ = fs::remove_file(&tmp_path);
            }
        } else {
            let _ = fs::write(path, out);
        }
    }
}

fn b01(val: bool) -> &'static str {
    if val { "1" } else { "0" }
}

/// Converts `(year, month, day)` to days since `1970-01-01` (Howard Hinnant's civil algorithm).
pub fn ymd_to_days(year: i32, month: u8, day: u8) -> i32 {
    let y = year - i32::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i32::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i32::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses `"YYYY-MM-DD"` into days since `1970-01-01`.
pub fn parse_ymd_days(date: &str) -> Option<i32> {
    let mut parts = date.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let d: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(ymd_to_days(y, m, d))
}

fn default_fav_apps() -> Vec<AppShortcut> {
    vec![
        AppShortcut {
            name: "Explorer".to_string(),
            path: "explorer.exe".to_string(),
        },
        AppShortcut {
            name: "Terminal".to_string(),
            path: "wt.exe".to_string(),
        },
        AppShortcut {
            name: "Notepad".to_string(),
            path: "notepad.exe".to_string(),
        },
        AppShortcut {
            name: "Calculator".to_string(),
            path: "calc.exe".to_string(),
        },
        AppShortcut {
            name: "Edge".to_string(),
            path: "msedge.exe".to_string(),
        },
    ]
}

fn koko_data_path(file_name: &str) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("Koko").join(file_name))
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_unescapes_fields() {
        let raw = "Buy milk\t& eggs\n\\check";
        let esc = escape_field(raw);
        assert!(!esc.contains('\t'));
        assert!(!esc.contains('\n'));
        assert_eq!(unescape_field(&esc), "Buy milk\t& eggs\n\\check");
    }

    #[test]
    fn roundtrips_store_serialization() {
        let mut store = KokoStore::default();
        store.user_name = Some("Ankit".to_string());
        store.clipboard_capture_enabled = false;
        store.recent_capture_enabled = true;
        store.shelf_paths = vec!["C:\\Docs\\notes.txt".to_string()];
        store.recent_apps = vec![AppShortcut {
            name: "Code".to_string(),
            path: "C:\\Tools\\Code.exe".to_string(),
        }];
        store.voice_engine = VoiceEngine::Kokoro;
        store.ai_provider = AiProvider::OpenRouter;
        store.local_model_id = "qwen3-4b".to_string();
        store.api_key_openrouter = "sk-or-test".to_string();
        let serialized = store.to_storage_string();
        let parsed = KokoStore::from_storage_str(&serialized);
        assert_eq!(parsed.user_name.as_deref(), Some("Ankit"));
        assert!(!parsed.clipboard_capture_enabled);
        assert!(parsed.recent_capture_enabled);
        assert_eq!(parsed.shelf_paths, store.shelf_paths);
        assert_eq!(parsed.recent_apps, store.recent_apps);
        assert_eq!(parsed.voice_engine, VoiceEngine::Kokoro);
        assert_eq!(KokoStore::default().voice_engine, VoiceEngine::Windows);
        assert_eq!(parsed.ai_provider, AiProvider::OpenRouter);
        assert_eq!(parsed.local_model_id, "qwen3-4b");
        assert_eq!(parsed.api_key_openrouter, "sk-or-test");
        assert_eq!(KokoStore::default().ai_provider, AiProvider::Local);
        assert_eq!(KokoStore::default().local_model_id, "qwen3-0.6b");
    }
}
